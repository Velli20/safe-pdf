//! Document-owned Core editing and disposable per-viewport annotation entries.
use crate::{
    actions::ActionTrigger,
    annotation_edit::AnnotationEdit,
    appearance_paint::{PaintedAppearance, PresentationState},
    commands::{AnnotationCommand, Operation},
    copied_page::CopiedPage,
    engine::{DocumentView, Snapshot, Unsaved},
    entry::AnnotationEntry,
    events::{Change, Event},
    import::ImportedDocument,
    layer_error::{AnnotationLayerError, AnnotationLayerResult},
    metadata::AnnotationFlags,
    models::{Annotation, AnnotationId, Point, Revision},
    pdf_data::{AnnotationAction, HideTarget, SourceAnnotation},
    projection,
    recorded_edit::NextIdentities,
    requests::{ActionReceipt, AnnotationCommandRequest, AnnotationReceipt, AnnotationTarget},
};
use pdf_graphics::{rect::Rect, viewport::PageViewport};
use pdf_object_reader::diagnostic::PdfReadDiagnostic;
use pdf_optional_content::{OcgState, OptionalContentProperties, OptionalContentState};
use std::{
    collections::{BTreeMap, BTreeSet, HashSet},
    sync::Arc,
};

/// Immutable page annotation entries with independent Core and viewport revisions.
///
/// Cloning shares the entries; the overlay hands out the same projection until an
/// edit touches the page or the host viewport changes.
#[derive(Clone)]
pub struct PreparedAnnotations {
    page: u32,
    revision: Revision,
    viewport_revision: u32,
    entries: Arc<[AnnotationEntry]>,
}

impl PreparedAnnotations {
    /// Returns the page containing these entries.
    pub fn page_index(&self) -> u32 {
        self.page
    }

    /// Returns the latest Core revision these entries are known to present.
    ///
    /// Edits to other pages advance this without reprojecting, so it identifies
    /// the document state the entries are valid for, not the projection's origin.
    pub fn revision(&self) -> Revision {
        self.revision
    }

    /// Returns the captured host viewport revision.
    pub fn viewport_revision(&self) -> u32 {
        self.viewport_revision
    }

    /// Borrows the projected entries in presentation order.
    pub fn entries(&self) -> &[AnnotationEntry] {
        &self.entries
    }
}

/// One Core engine per document, independent of page mounts and backend resources.
pub struct AnnotationOverlay {
    document: ImportedDocument,
    pages: BTreeMap<u32, PreparedAnnotations>,
    /// Revision of the last edit touching each annotation; absent means unedited.
    modified: BTreeMap<u32, Revision>,
    /// Revision every imported annotation was last changed at.
    imported: Revision,
    /// Runtime optional content visibility. Disposable presentation state that is
    /// never persisted and never advances the document revision.
    optional_content: OptionalContentState,
    /// The operations accepted since the last edit was taken.
    operations: Vec<Operation>,
}

impl AnnotationOverlay {
    /// Imports one source annotation slice per page once and retains valid
    /// annotations and field groups.
    ///
    /// `optional_content` is the document catalog's `/OCProperties`, which seeds
    /// which groups start visible. A document that declares none hides nothing.
    /// `form_appearance` is the interactive form's `/DA`, which widgets whose field
    /// hierarchy declares none are drawn and edited with.
    ///
    /// # Errors
    ///
    /// Returns identity/resource errors on document initialization. Individual bad
    /// source records are retained as diagnostics without partially importing fields.
    pub fn new<'a>(
        pages: impl IntoIterator<Item = &'a [SourceAnnotation]>,
        optional_content: Option<&OptionalContentProperties>,
        form_appearance: Option<&[u8]>,
    ) -> AnnotationLayerResult<Self> {
        let pages: Vec<_> = pages.into_iter().collect();
        let mut document = ImportedDocument::new(&pages, form_appearance)?;
        document.engine.forget_edit();
        let imported = document.engine.view().data().revision;
        Ok(Self {
            document,
            pages: BTreeMap::new(),
            modified: BTreeMap::new(),
            imported,
            optional_content: optional_content.map_or_else(
                OptionalContentState::default,
                OptionalContentState::from_properties,
            ),
            operations: Vec::new(),
        })
    }

    /// Returns the runtime optional content visibility shared with page content.
    pub fn optional_content(&self) -> &OptionalContentState {
        &self.optional_content
    }

    /// Follows a change of the optional content that the document declares, as when pages of
    /// another one are added. Groups declared before keep their visibility.
    pub fn redeclare_optional_content(&mut self, properties: &OptionalContentProperties) {
        self.optional_content.redeclare(properties);
    }

    /// Returns the number of pages, including adopted ones. The next adopted page gets it as its
    /// number.
    pub fn page_count(&self) -> u32 {
        self.document.engine.view().data().document.page_count
    }

    /// Adopts the annotations and fields of pages that were added to the document, given by one
    /// source annotation slice per page, and returns the number of the first. The others have
    /// the numbers after it.
    ///
    /// This is an edit that [`Self::take_edit`] returns, also when it fails. Undoing it frees the
    /// numbers. Bad source records are retained as diagnostics.
    ///
    /// # Errors
    /// Fails when there are too many pages or revisions.
    pub fn adopt_pages<'a>(
        &mut self,
        pages: impl IntoIterator<Item = &'a [SourceAnnotation]>,
    ) -> AnnotationLayerResult<u32> {
        let pages: Vec<_> = pages.into_iter().collect();
        let first = self.document.adopt_pages(&pages)?;
        self.invalidate(&BTreeSet::new(), self.revision());
        Ok(first)
    }

    /// Adopts a copy of the page `original` as [`Self::adopt_pages`] does. `sources` are the
    /// annotations of the copy, which have to be those the original was read with, in the same
    /// order. What was edited on the original since is edited on the copy as well.
    ///
    /// # Errors
    /// Fails as [`Self::adopt_pages`] does, or when there is no page `original`.
    pub fn adopt_copy(
        &mut self,
        sources: &[SourceAnnotation],
        original: u32,
    ) -> AnnotationLayerResult<u32> {
        self.page_view(original)?;
        let number = self.document.adopt_pages(&[sources])?;
        CopiedPage::new(&mut self.document, original, number).edit_like_original()?;
        self.invalidate(&BTreeSet::new(), self.revision());
        Ok(number)
    }

    /// Returns import diagnostics ordered by page and object; does not mutate state.
    pub fn diagnostics(&self) -> &[PdfReadDiagnostic] {
        &self.document.diagnostics
    }

    /// Returns the current document revision, independent of mounted pages.
    pub fn revision(&self) -> Revision {
        self.document.engine.view().data().revision
    }

    /// Copies the current annotations and fields, for writing them into the document they
    /// were imported from.
    pub fn snapshot(&self) -> Snapshot<Unsaved> {
        self.document.engine.snapshot()
    }

    /// Returns the position of the imported annotation `id` among its page's source
    /// annotations; `None` for one created or deleted since.
    pub fn source_position(&self, id: AnnotationId) -> Option<usize> {
        self.annotation(id)?;
        Some(self.document.places.get(&id)?.position)
    }

    /// Projects a complete page from borrowed Core state through `viewport`, the
    /// host's PDF page to logical device mapping. `viewport_revision`
    /// identifies the host layout so stale events can be rejected.
    ///
    /// # Errors
    ///
    /// Rejects absent pages and invalid geometry. Does not mutate the Core engine or
    /// render page content.
    pub fn prepare(
        &mut self,
        page: u32,
        viewport: &PageViewport,
        viewport_revision: u32,
    ) -> AnnotationLayerResult<PreparedAnnotations> {
        let prepared = self.project_page(page, viewport, viewport_revision)?;
        self.pages.insert(page, prepared.clone());
        Ok(prepared)
    }

    /// Returns a cached page or rebuilds its invalidated annotation presentation.
    ///
    /// # Errors
    /// Propagates projection errors. Retrying is safe after a committed edit: this
    /// method never redispatches commands and never reimports deleted PDF records.
    pub fn prepared(
        &mut self,
        page: u32,
        viewport: &PageViewport,
        viewport_revision: u32,
    ) -> AnnotationLayerResult<PreparedAnnotations> {
        match self.cached(page, viewport_revision) {
            Some(cached) => Ok(cached.clone()),
            None => self.prepare(page, viewport, viewport_revision),
        }
    }

    /// Returns the source appearances of `page`'s displayed button and read-only text
    /// widgets, selected by live field state, and of annotations drawn from their appearance,
    /// in presentation order, for painting on the page canvas. The widget `presentation`
    /// marks pressed draws its down appearance, and the text entry it marks editing draws
    /// without its value.
    ///
    /// # Errors
    /// Rejects absent pages and widgets whose bound field is missing.
    pub fn painted_appearances(
        &self,
        page: u32,
        presentation: PresentationState,
    ) -> AnnotationLayerResult<Vec<PaintedAppearance>> {
        let view = self.page_view(page)?;
        self.page_annotations(&view, page)
            .into_iter()
            .filter_map(|annotation| {
                PaintedAppearance::new(annotation, &view, &self.optional_content, presentation)
                    .transpose()
            })
            .collect()
    }

    /// Returns the source artwork of the displayed stamp, note or free text `id`, for
    /// drawing into the annotation's own presentation; `None` for other annotations.
    pub fn artwork(&self, id: AnnotationId) -> Option<PaintedAppearance> {
        PaintedAppearance::artwork(self.annotation(id)?, &self.optional_content)
    }

    /// Returns the painted appearance of the displayed text entry `id` with its live value,
    /// whose `/DA` font a host shows the value being edited in; `None` for other annotations.
    ///
    /// # Errors
    /// Rejects a widget whose bound field is missing.
    pub fn text_entry(&self, id: AnnotationId) -> AnnotationLayerResult<Option<PaintedAppearance>> {
        let Some(annotation) = self.annotation(id) else {
            return Ok(None);
        };
        PaintedAppearance::text_entry(
            annotation,
            &self.document.engine.view(),
            &self.optional_content,
        )
    }

    /// Validates a GUI context, clamps interactive dragging, and dispatches one edit.
    /// `viewport_revision` and `page_bounds` are required for a mounted target and dragging.
    /// Programmatic operations omit the target and retain Core's unclamped semantics.
    ///
    /// # Errors
    /// Rejects stale revisions, mismatched controls, prohibited edits, invalid bounds,
    /// and Core validation errors before mutation. Successful commands invalidate
    /// caches before returning; later projection errors cannot undo the commit.
    pub fn accept_event(
        &mut self,
        mut command: AnnotationCommandRequest,
        viewport_revision: Option<u32>,
        page_bounds: Option<Rect>,
    ) -> AnnotationLayerResult<AnnotationReceipt> {
        if let Some(target) = &command.target {
            let annotation = self.mounted_annotation(target, viewport_revision)?;
            authorize(annotation, &command.command.operation)?;
            if let Operation::Translate { delta, .. } = &mut command.command.operation {
                *delta = self.clamp_drag(annotation, *delta, page_bounds)?;
            }
        }
        let deleted_page = self.page_of_deleted(&command.command.operation);
        let event = self.dispatch(command.command)?;
        let pages = self.record_change(&event, deleted_page);
        self.invalidate(&pages, event.revision);
        Ok(AnnotationReceipt {
            event,
            pages: pages.into_iter().collect(),
        })
    }

    /// Runs the action `trigger` selects on annotation `id`, step by step in order.
    ///
    /// Hide steps fold into one net change per target, committed as a single Core
    /// edit that sets or clears each target's hidden flag; targets already in that
    /// state are left alone, so a repeated action advances no revision. Optional
    /// content steps change presentation state only. Every other step is returned
    /// for the host, which owns navigation and other side effects.
    ///
    /// The action's `/PreserveRB` is accepted and ignored, because `/RBGroups`
    /// radio relationships are not modelled; a group is turned on without turning
    /// off the siblings a full reader would.
    ///
    /// # Errors
    /// Rejects an unknown annotation, and propagates Core errors from the hide edit.
    pub fn perform_action(
        &mut self,
        id: AnnotationId,
        trigger: ActionTrigger,
    ) -> AnnotationLayerResult<ActionReceipt> {
        let action = self
            .annotation(id)
            .ok_or(AnnotationLayerError::InvalidInput("action annotation"))?
            .trigger_action(trigger);
        let Some(action) = action else {
            return Ok(ActionReceipt::default());
        };
        let mut visibility = Vec::new();
        let mut pages = BTreeSet::new();
        let mut host_actions = Vec::new();
        for step in action.steps() {
            match step {
                AnnotationAction::Hide { targets, hide } => {
                    self.collect_hide_targets(targets, *hide, &mut visibility);
                }
                AnnotationAction::SetOCGState { state, .. } => {
                    let changed = self.apply_optional_content(state);
                    for page in &changed {
                        self.pages.remove(page);
                    }
                    pages.extend(changed);
                }
                other => host_actions.push(other.clone()),
            }
        }
        let revision = match self.set_hidden(&visibility)? {
            Some(event) => {
                let changed = self.record_change(&event, None);
                self.invalidate(&changed, event.revision);
                pages.extend(changed);
                Some(event.revision)
            }
            None => None,
        };
        Ok(ActionReceipt {
            revision,
            pages: pages.into_iter().collect(),
            host_actions,
        })
    }

    /// Takes what was edited since this was last called, so that it can be undone with
    /// [`Self::exchange`]. Optional content visibility is not part of it.
    pub fn take_edit(&mut self) -> AnnotationEdit {
        let mut edit = self.document.engine.take_edit();
        edit.operations = std::mem::take(&mut self.operations);
        edit
    }

    /// Returns the identities that the next new annotation and field get.
    pub fn next_identities(&self) -> NextIdentities {
        self.document.engine.next_identities()
    }

    /// Skips identities, so that the next new annotation and field get `next`. This is no edit.
    ///
    /// # Errors
    /// Fails without changing anything when one of them may already have been given.
    pub fn skip_identities(&mut self, next: NextIdentities) -> AnnotationLayerResult<()> {
        let current = self.next_identities();
        if next.annotation < current.annotation || next.field < current.field {
            return Err(AnnotationLayerError::InvalidInput("next identities"));
        }
        self.document.engine.set_next_identities(next);
        Ok(())
    }

    /// Returns the pages whose annotation presentation changes when `edit` is undone or made
    /// again.
    pub fn edited_pages(&self, edit: &AnnotationEdit) -> BTreeSet<u32> {
        let view = self.document.engine.view();
        let live = view.data().annotations.iter();
        live.filter(|annotation| edit.affects(annotation))
            .chain(edit.replaced_annotations())
            .map(|annotation| annotation.page.0)
            .collect()
    }

    /// Undoes `edit`, or makes it again if it was undone. Later edits have to be undone before.
    /// The revision only advances when `edit` has something to change.
    ///
    /// # Errors
    /// Fails without changing anything when there are no revisions left.
    pub fn exchange(&mut self, edit: &mut AnnotationEdit) -> AnnotationLayerResult<()> {
        if edit.is_empty() {
            return Ok(());
        }
        let pages = self.edited_pages(edit);
        let revision = self.document.engine.exchange(edit)?;
        let view = self.document.engine.view();
        let live = view.data().annotations.iter();
        self.modified.extend(
            live.filter(|annotation| edit.affects(annotation))
                .map(|annotation| (annotation.id.0, revision)),
        );
        self.invalidate(&pages, revision);
        Ok(())
    }

    /// Makes one edit, and records its operation once it is accepted.
    fn dispatch(&mut self, command: AnnotationCommand) -> AnnotationLayerResult<Event> {
        let operation = command.operation.clone();
        let event = self.document.engine.dispatch(command)?;
        self.operations.push(operation);
        Ok(event)
    }

    /// Records `hide` for every annotation a hide step names, replacing the state an
    /// earlier step recorded for the same annotation.
    fn collect_hide_targets(
        &self,
        targets: &[HideTarget],
        hide: bool,
        visibility: &mut Vec<(AnnotationId, bool)>,
    ) {
        let view = self.document.engine.view();
        let matched = view
            .data()
            .annotations
            .iter()
            .filter(|annotation| targets.iter().any(|t| annotation.is_hide_target(t)));
        for annotation in matched {
            match visibility.iter_mut().find(|(id, _)| *id == annotation.id) {
                Some((_, state)) => *state = hide,
                None => visibility.push((annotation.id, hide)),
            }
        }
    }

    /// Commits the hidden flags in `visibility` that differ from the live ones, or
    /// returns `None` when every annotation is already in its requested state.
    fn set_hidden(
        &mut self,
        visibility: &[(AnnotationId, bool)],
    ) -> AnnotationLayerResult<Option<Event>> {
        let (mut hidden, mut shown) = (Vec::new(), Vec::new());
        {
            let view = self.document.engine.view();
            for (id, hide) in visibility {
                let is_hidden = view
                    .annotation(*id)
                    .is_some_and(|a| a.metadata.flags.contains(AnnotationFlags::HIDDEN));
                match (hide, is_hidden) {
                    (true, false) => hidden.push(*id),
                    (false, true) => shown.push(*id),
                    _ => {}
                }
            }
        }
        if hidden.is_empty() && shown.is_empty() {
            return Ok(None);
        }
        let event = self.dispatch(AnnotationCommand {
            expected_revision: self.revision(),
            operation: Operation::SetHidden { hidden, shown },
        })?;
        Ok(Some(event))
    }

    /// Applies `state` and reports the pages holding an annotation that depends on
    /// a group whose visibility changed. The engine view is released before the
    /// caller evicts the snapshots those pages own.
    fn apply_optional_content(&mut self, state: &OcgState) -> BTreeSet<u32> {
        let changed = self.optional_content.apply(state);
        if changed.is_empty() {
            return BTreeSet::new();
        }
        self.document
            .engine
            .view()
            .data()
            .annotations
            .iter()
            .filter(|annotation| {
                annotation
                    .optional_content()
                    .is_some_and(|content| content.depends_on(&changed))
            })
            .map(|annotation| annotation.page.0)
            .collect()
    }

    /// Drops only a page's disposable presentation; Core values survive eviction.
    pub fn remove_page(&mut self, page: u32) {
        self.pages.remove(&page);
    }

    /// Drops all disposable snapshots without deleting annotations or fields.
    pub fn clear(&mut self) {
        self.pages.clear();
    }

    /// The page's snapshot when it still matches both the host viewport and Core.
    fn cached(&self, page: u32, viewport_revision: u32) -> Option<&PreparedAnnotations> {
        self.pages.get(&page).filter(|snapshot| {
            snapshot.viewport_revision == viewport_revision && snapshot.revision == self.revision()
        })
    }

    /// Projects every annotation on `page` without touching the snapshot cache.
    fn project_page(
        &self,
        page: u32,
        viewport: &PageViewport,
        viewport_revision: u32,
    ) -> AnnotationLayerResult<PreparedAnnotations> {
        let view = self.page_view(page)?;
        let annotations = self.page_annotations(&view, page);
        let popup_parents: HashSet<AnnotationId> = annotations
            .iter()
            .filter_map(|annotation| annotation.content.payload.popup_parent())
            .collect();
        let entries = annotations
            .iter()
            .map(|annotation| {
                let has_popup = popup_parents.contains(&annotation.id);
                self.project_entry(&view, annotation, viewport, has_popup)
            })
            .collect::<AnnotationLayerResult<Arc<[_]>>>()?;
        Ok(PreparedAnnotations {
            page,
            revision: view.data().revision,
            viewport_revision,
            entries,
        })
    }

    /// A page's annotations in source traversal order, with host-created ones last.
    fn page_annotations<'a>(&self, view: &DocumentView<'a>, page: u32) -> Vec<&'a Annotation> {
        let mut annotations = view
            .data()
            .annotations
            .iter()
            .filter(|annotation| annotation.page.0 == page)
            .collect::<Vec<_>>();
        annotations.sort_by_key(|annotation| {
            let place = self.document.places.get(&annotation.id);
            let order = place.map_or(usize::MAX, |place| place.position);
            (order, annotation.id.0)
        });
        annotations
    }

    /// Projects one annotation with its edit revision.
    fn project_entry(
        &self,
        view: &DocumentView<'_>,
        annotation: &Annotation,
        viewport: &PageViewport,
        has_popup: bool,
    ) -> AnnotationLayerResult<AnnotationEntry> {
        projection::project(
            annotation,
            view,
            &self.optional_content,
            viewport,
            self.modified_revision(annotation.id),
            has_popup,
        )
    }

    /// Revision that last changed `id`: its edit, or the import for untouched records.
    fn modified_revision(&self, id: AnnotationId) -> Revision {
        self.modified.get(&id.0).copied().unwrap_or(self.imported)
    }

    /// The annotation a mounted control targets, once its page and viewport are current.
    ///
    /// # Errors
    /// `StaleRevision` when the host viewport differs from the target's or the page is
    /// no longer mounted at that revision; invalid input when the id is not on that page.
    fn mounted_annotation(
        &self,
        target: &AnnotationTarget,
        viewport_revision: Option<u32>,
    ) -> AnnotationLayerResult<&Annotation> {
        let viewport_revision = viewport_revision.ok_or(AnnotationLayerError::StaleRevision)?;
        let mounted = self
            .pages
            .get(&target.page)
            .is_some_and(|snapshot| snapshot.viewport_revision == target.viewport_revision);
        if viewport_revision != target.viewport_revision || !mounted {
            return Err(AnnotationLayerError::StaleRevision);
        }
        self.annotation(target.annotation_id)
            .filter(|annotation| annotation.page.0 == target.page)
            .ok_or(AnnotationLayerError::InvalidInput("annotation target"))
    }

    /// Clamps an interactive drag so the annotation stays inside `page_bounds`.
    fn clamp_drag(
        &self,
        annotation: &Annotation,
        delta: Point,
        page_bounds: Option<Rect>,
    ) -> AnnotationLayerResult<Point> {
        let page = page_bounds.ok_or(AnnotationLayerError::InvalidInput("drag page bounds"))?;
        annotation
            .content
            .bounds()?
            .clamp_translation(delta, &page)
            .ok_or(AnnotationLayerError::InvalidInput("drag translation"))
    }

    /// Page of a delete target, captured before Core forgets the annotation.
    fn page_of_deleted(&self, operation: &Operation) -> Option<u32> {
        match operation {
            Operation::Delete { id } => self.page_of(*id),
            _ => None,
        }
    }

    fn page_of(&self, id: AnnotationId) -> Option<u32> {
        self.annotation(id).map(|annotation| annotation.page.0)
    }

    /// Borrow a live annotation by identity.
    fn annotation(&self, id: AnnotationId) -> Option<&Annotation> {
        self.document.engine.view().annotation(id)
    }

    /// The live view, once `page` is known to exist.
    fn page_view(&self, page: u32) -> AnnotationLayerResult<DocumentView<'_>> {
        let view = self.document.engine.view();
        if page >= view.data().document.page_count {
            return Err(AnnotationLayerError::PageOutOfRange(page));
        }
        Ok(view)
    }

    /// Records which annotations `event` touched and returns the pages to refresh.
    fn record_change(&mut self, event: &Event, deleted_page: Option<u32>) -> BTreeSet<u32> {
        let mut pages = BTreeSet::new();
        match &event.change {
            Change::Created(id) | Change::Updated(id) => {
                pages.extend(self.page_of(*id));
                self.modified.insert(id.0, event.revision);
            }
            Change::Deleted(id) => {
                pages.extend(deleted_page);
                self.modified.remove(&id.0);
            }
            Change::FieldUpdated { widgets: ids, .. }
            | Change::VisibilityUpdated { annotations: ids } => {
                for id in ids {
                    pages.extend(self.page_of(*id));
                    self.modified.insert(id.0, event.revision);
                }
            }
            _ => {}
        }
        pages
    }

    /// Drops the touched snapshots and marks the rest valid at `revision`.
    fn invalidate(&mut self, pages: &BTreeSet<u32>, revision: Revision) {
        for page in pages {
            self.pages.remove(page);
        }
        for snapshot in self.pages.values_mut() {
            snapshot.revision = revision;
        }
    }
}

/// Whether a mounted control may issue `operation` against its own annotation.
///
/// # Errors
///
/// `TargetMismatch` when the operation names another annotation or field, or the
/// annotation's flags and kind prohibit that edit.
fn authorize(annotation: &Annotation, operation: &Operation) -> AnnotationLayerResult<()> {
    let bound_field = annotation.content.payload.bound_field();
    let permitted = match operation {
        Operation::Translate { id, .. } => *id == annotation.id && annotation.can_translate(),
        Operation::SetFreeTextText { id, .. } => {
            *id == annotation.id && annotation.can_edit_free_text()
        }
        Operation::SetText { field, .. }
        | Operation::SetCheckbox { field, .. }
        | Operation::SetCheckboxGroupSelection { field, .. }
        | Operation::SetRadioSelection { field, .. }
        | Operation::SetListSelection { field, .. }
        | Operation::SetComboValue { field, .. } => {
            Some(*field) == bound_field && annotation.metadata.can_edit_contents()
        }
        Operation::Delete { id } | Operation::ReplaceContent { id, .. } => *id == annotation.id,
        _ => false,
    };
    permitted
        .then_some(())
        .ok_or(AnnotationLayerError::TargetMismatch)
}
