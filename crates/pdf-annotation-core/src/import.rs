//! One-time PDF adoption into document-owned Core state.
use crate::{
    commands::{AnnotationCommand, Operation},
    engine::AnnotationEngine,
    events::Change,
    layer_error::{AnnotationLayerError, AnnotationLayerResult},
    models::{AnnotationId, DocumentDescriptor, DocumentId, NewAnnotation, PageIndex},
    pdf_data::{DefaultAppearance, NativeAnnotation as Source, SourceAnnotation, WidgetAnnotation},
    session_store::SessionStore,
    source_fields::SourceFieldGroup,
    widgets::WidgetBinding,
};
use pdf_object_reader::{
    diagnostic::{PdfReadDiagnostic, PdfReadDiagnosticKind},
    object_id::ObjectId,
};
use std::{borrow::Cow, collections::BTreeMap};

pub(crate) type Engine = AnnotationEngine<SessionStore>;

/// Widgets sharing a terminal field group together; a widget without one stands alone
/// under its page and source identity.
type SourceFieldKey = (Option<u32>, u32, usize);

/// Where a source annotation is in the document.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) struct SourcePlace {
    /// The number of its page.
    pub page: u32,
    /// Its position in the page's source traversal.
    pub position: usize,
}

pub(crate) struct ImportedDocument {
    pub engine: Engine,
    /// Place of each adopted annotation by identity, for stable presentation order. Those of
    /// deleted annotations stay.
    pub places: BTreeMap<AnnotationId, SourcePlace>,
    pub diagnostics: Vec<PdfReadDiagnostic>,
    /// The interactive form's `/DA`.
    form_appearance: Option<DefaultAppearance>,
}

/// One source annotation at its position in the page's traversal.
#[derive(Clone, Copy)]
struct SourceRecord<'a> {
    page: u32,
    order: usize,
    source: &'a SourceAnnotation,
}

impl SourceRecord<'_> {
    /// Records why this source was not adopted. The source retains only its object
    /// number, so the generation is reported as zero; inline dictionaries have no object.
    fn reject(&self, error: impl std::fmt::Display) -> PdfReadDiagnostic {
        let object = self
            .source
            .object_number
            .map(|number| ObjectId::new(number, 0));
        PdfReadDiagnostic::new(PdfReadDiagnosticKind::AnnotationImport, None, object, error)
            .on_page(self.page)
    }
}

/// Adopts the sources of pages in three passes: standalone annotations first, then
/// field groups, then popups, which need their parents' Core identities.
struct Importer<'a> {
    document: &'a mut ImportedDocument,
    /// Core identity of each adopted source by page and object number, for popup parents.
    objects: BTreeMap<(u32, u32), AnnotationId>,
    groups: BTreeMap<SourceFieldKey, Vec<SourceRecord<'a>>>,
    popups: Vec<(SourceRecord<'a>, Option<u32>)>,
}

impl<'a> Importer<'a> {
    fn new(document: &'a mut ImportedDocument) -> Self {
        Self {
            document,
            objects: BTreeMap::new(),
            groups: BTreeMap::new(),
            popups: Vec::new(),
        }
    }

    /// Adopts every standalone source and queues widgets and popups for later passes. The
    /// pages have the numbers from `first` on.
    fn collect(&mut self, first: u32, pages: &'a [Vec<Cow<'a, SourceAnnotation>>]) {
        for (page, sources) in (first..).zip(pages) {
            for (order, source) in sources.iter().enumerate() {
                let record = SourceRecord {
                    page,
                    order,
                    source,
                };
                match &source.kind {
                    Source::Widget(v) => {
                        let key = v
                            .field_id
                            .map_or((None, page, order), |id| (Some(id), 0, 0));
                        self.groups.entry(key).or_default().push(record);
                    }
                    Source::Popup(v) => self.popups.push((record, v.parent)),
                    _ => self.adopt(record, None, None),
                }
            }
        }
    }

    /// Inserts one source, retaining its identity or the reason it was rejected.
    fn adopt(
        &mut self,
        record: SourceRecord<'a>,
        binding: Option<WidgetBinding>,
        parent: Option<AnnotationId>,
    ) {
        match insert(&mut self.document.engine, record, binding, parent) {
            Ok(id) => self.remember(record, id),
            Err(error) => self.document.diagnostics.push(record.reject(error)),
        }
    }

    fn remember(&mut self, record: SourceRecord<'a>, id: AnnotationId) {
        if let Some(object) = record.source.object_number {
            self.objects.insert((record.page, object), id);
        }
        let place = SourcePlace {
            page: record.page,
            position: record.order,
        };
        self.document.places.insert(id, place);
    }

    /// Creates each queued field group, or rejects all of its members together.
    fn import_groups(&mut self) {
        let groups = std::mem::take(&mut self.groups);
        for members in groups.values() {
            let sources: Vec<_> = members.iter().map(|record| record.source).collect();
            let adopted = SourceFieldGroup::try_from(sources.as_slice())
                .map_err(AnnotationLayerError::from)
                .and_then(|group| {
                    self.document
                        .engine
                        .append_atomically(|engine| insert_group(engine, members, group))
                });
            match adopted {
                Ok(ids) => {
                    for (record, id) in members.iter().zip(ids) {
                        self.remember(*record, id);
                    }
                }
                Err(error) => self
                    .document
                    .diagnostics
                    .extend(members.iter().map(|record| record.reject(&error))),
            }
        }
    }

    /// Adopts queued popups whose parents were imported on the same page.
    fn import_popups(&mut self) {
        for (record, parent_object) in std::mem::take(&mut self.popups) {
            let parent = match parent_object {
                Some(object) => match self.objects.get(&(record.page, object)) {
                    Some(id) => Some(*id),
                    None => {
                        self.document
                            .diagnostics
                            .push(record.reject("popup parent was not imported on this page"));
                        continue;
                    }
                },
                None => None,
            };
            self.adopt(record, None, parent);
        }
    }
}

impl ImportedDocument {
    /// Adopts one source annotation slice per page, in page order. A widget whose field
    /// hierarchy has no `/DA` takes `form_appearance`, the interactive form's `/DA`.
    pub(crate) fn new(
        pages: &[&[SourceAnnotation]],
        form_appearance: Option<&[u8]>,
    ) -> AnnotationLayerResult<Self> {
        let page_count =
            u32::try_from(pages.len()).map_err(|_| AnnotationLayerError::ResourceLimit)?;
        let descriptor = DocumentDescriptor {
            id: DocumentId("session".into()),
            page_count,
        };
        let mut document = Self {
            engine: Engine::new(descriptor, SessionStore)?,
            places: BTreeMap::new(),
            diagnostics: Vec::new(),
            form_appearance: form_appearance.map(DefaultAppearance::parse),
        };
        document.import(0, pages);
        Ok(document)
    }

    /// Adopts the annotations of pages added at the end, and returns the number of the first.
    /// The pages of an undone addition can have had the same numbers.
    ///
    /// # Errors
    /// Fails when there are too many pages.
    pub(crate) fn adopt_pages(
        &mut self,
        pages: &[&[SourceAnnotation]],
    ) -> AnnotationLayerResult<u32> {
        let count = u32::try_from(pages.len()).map_err(|_| AnnotationLayerError::ResourceLimit)?;
        let first = self.engine.add_pages(count)?;
        self.diagnostics
            .retain(|diagnostic| diagnostic.page.is_none_or(|page| page < first));
        self.import(first, pages);
        let places = &self.places;
        self.engine
            .finish_adoption(|id| places.get(&id).map(|place| place.position));
        Ok(first)
    }

    /// The annotation read from the source annotation at `place`, which can be deleted.
    pub(crate) fn annotation_at(&self, place: SourcePlace) -> Option<AnnotationId> {
        // An undone addition can have had a page with the same number earlier.
        let mut places = self.places.iter().rev();
        places.find_map(|(id, other)| (*other == place).then_some(*id))
    }

    /// Adopts the annotations of `pages`, which have the numbers from `first` on.
    fn import(&mut self, first: u32, pages: &[&[SourceAnnotation]]) {
        let form_appearance = self.form_appearance.clone();
        let pages: Vec<Vec<_>> = pages
            .iter()
            .map(|sources| {
                sources
                    .iter()
                    .map(|source| source.with_form_appearance(form_appearance.as_ref()))
                    .collect()
            })
            .collect();
        let mut importer = Importer::new(self);
        importer.collect(first, &pages);
        importer.import_groups();
        importer.import_popups();
        self.diagnostics
            .sort_by_key(|diagnostic| (diagnostic.page, diagnostic.object));
    }
}

impl SourceAnnotation {
    /// This source as adopted under an interactive form whose `/DA` is `form_appearance`:
    /// a widget without a `/DA` of its own takes the form's; any other source is kept.
    fn with_form_appearance(&self, form_appearance: Option<&DefaultAppearance>) -> Cow<'_, Self> {
        match (&self.kind, form_appearance) {
            (Source::Widget(widget), Some(form)) if widget.default_appearance.is_none() => {
                Cow::Owned(Self {
                    kind: Source::Widget(Box::new(WidgetAnnotation {
                        default_appearance: Some(form.clone()),
                        ..widget.as_ref().clone()
                    })),
                    ..self.clone()
                })
            }
            _ => Cow::Borrowed(self),
        }
    }
}

fn dispatch(engine: &mut Engine, operation: Operation) -> AnnotationLayerResult<Change> {
    Ok(engine
        .dispatch(AnnotationCommand {
            expected_revision: engine.view().data().revision,
            operation,
        })?
        .change)
}

fn insert(
    engine: &mut Engine,
    record: SourceRecord<'_>,
    binding: Option<WidgetBinding>,
    parent: Option<AnnotationId>,
) -> AnnotationLayerResult<AnnotationId> {
    let annotation =
        NewAnnotation::from_source(PageIndex(record.page), record.source, binding, parent)?;
    match dispatch(engine, Operation::Create { annotation })? {
        Change::Created(id) => Ok(id),
        _ => Err(AnnotationLayerError::UnexpectedChange),
    }
}

/// Creates one shared field and every widget bound to it, in member order.
fn insert_group(
    engine: &mut Engine,
    members: &[SourceRecord<'_>],
    group: SourceFieldGroup,
) -> AnnotationLayerResult<Vec<AnnotationId>> {
    let SourceFieldGroup { field, bindings } = group;
    let field = match dispatch(engine, Operation::CreateField { field })? {
        Change::FieldCreated(id) => id,
        _ => return Err(AnnotationLayerError::UnexpectedChange),
    };
    members
        .iter()
        .enumerate()
        .map(|(index, record)| insert(engine, *record, bindings.binding(field, index), None))
        .collect()
}
