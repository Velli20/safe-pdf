use std::collections::{BTreeMap, BTreeSet};
use std::marker::PhantomData;

use crate::adopted_pages::AdoptedPages;
use crate::annotation_edit::AnnotationEdit;
use crate::commands::{AnnotationCommand, Operation};
use crate::error::{CoreError, ValidationError};
use crate::events::{Change, Event};
use crate::field_calculator::{CalculatedValue, FieldCalculator};
use crate::field_validation::FieldValue;
use crate::fields::{Field, FieldId, FieldIssue, FieldIssueKind, FieldKind, NewField};
use crate::kind::AnnotationKind;
use crate::metadata::AnnotationFlags;
use crate::models::{
    Annotation, AnnotationContent, AnnotationId, DocumentData, DocumentDescriptor, NewAnnotation,
    Point, Revision, SCHEMA_VERSION,
};
use crate::store::AnnotationStore;
use crate::validate::Validate;

/// Marker for a snapshot with no storage acknowledgement.
#[derive(Debug)]
pub enum Unsaved {}

/// Marker proving storage acknowledged this exact snapshot, not future edits.
#[derive(Debug)]
pub enum Persisted {}

/// Immutable owned snapshot whose persistence state cannot be forged via serde.
///
/// Serialize its DTO through [`Self::data`]. Only [`AnnotationEngine::save`]
/// creates a persisted snapshot. Neither marker is stored in sidecar JSON.
///
/// ```compile_fail
/// use pdf_annotation_core::engine::{Persisted, Snapshot};
/// use pdf_annotation_core::models::DocumentData;
/// fn forge(data: DocumentData) -> Snapshot<Persisted> {
///     Snapshot { data, adopted: Vec::new(), state: std::marker::PhantomData }
/// }
/// ```
///
/// Deserialization yields data, never a storage acknowledgement:
///
/// ```compile_fail
/// use pdf_annotation_core::engine::{Persisted, Snapshot};
/// fn decode(json: &str) -> Result<Snapshot<Persisted>, serde_json::Error> {
///     serde_json::from_str(json)
/// }
/// ```
#[derive(Debug)]
pub struct Snapshot<State> {
    data: DocumentData,
    adopted: Vec<AdoptedPages>,
    state: PhantomData<State>,
}

impl<State> Snapshot<State> {
    /// Borrow snapshot data for serialization or inspection without mutation.
    pub fn data(&self) -> &DocumentData {
        &self.data
    }

    /// Takes the snapshot data.
    pub fn into_data(self) -> DocumentData {
        self.data
    }

    /// The pages added after the document was imported, as they were read, in the order of
    /// their numbers.
    pub fn adopted_pages(&self) -> &[AdoptedPages] {
        &self.adopted
    }
}

/// Immutable, allocation-free access to live state, scoped to an engine borrow.
///
/// An outstanding view prevents mutable command dispatch or saving.
///
/// ```compile_fail
/// use pdf_annotation_core::engine::DocumentView;
/// fn mutate(view: DocumentView<'_>) {
///     view.data().annotations.clear();
/// }
/// ```
pub struct DocumentView<'a> {
    data: &'a DocumentData,
    last_saved_revision: Option<Revision>,
}

impl<'a> DocumentView<'a> {
    /// Borrow the validated document DTO for host rendering or serialization.
    pub fn data(&self) -> &'a DocumentData {
        self.data
    }

    /// Borrow an annotation by identity, returning `None` when it is absent.
    pub fn annotation(&self, id: AnnotationId) -> Option<&'a Annotation> {
        self.data.annotation(id)
    }

    /// Borrow a shared field without exposing mutable state to the host.
    pub fn field(&self, id: FieldId) -> Option<&'a Field> {
        self.data.field(id)
    }

    /// Report missing required values in field insertion order for host submission.
    ///
    /// Empty text, unchecked checkboxes, unselected radio/list/combo fields, and
    /// empty combo custom text are incomplete. Whitespace text and selected options
    /// with empty export values count as filled. Include read-only and unplaced
    /// fields. Return at most one issue per field without changing any revision.
    /// Incompleteness never prevents creation, loading, value edits, or saving.
    pub fn completeness_issues(&self) -> Vec<FieldIssue> {
        self.data
            .fields
            .iter()
            .filter(|field| field.definition.required && field.definition.content.is_empty())
            .map(|field| FieldIssue {
                field: field.id,
                kind: FieldIssueKind::RequiredValueMissing,
            })
            .collect()
    }

    /// Return the last successfully saved revision, or `None` before first save.
    pub fn last_saved_revision(&self) -> Option<Revision> {
        self.last_saved_revision
    }

    /// Report whether the current revision lacks storage acknowledgement.
    pub fn is_dirty(&self) -> bool {
        self.last_saved_revision != Some(self.data.revision)
    }
}

/// Exclusive owner of validated live state and its host-provided store.
///
/// Commands apply only in memory. Each accepted command advances the revision
/// once, including equivalent-content edits; rejected commands change nothing.
/// Loading and commands validate all data before replacing live state. Geometry
/// need not fit page bounds because this boundary knows page count, not size.
///
/// The store contract requires hosts to coordinate concurrent writers. This
/// synchronous API introduces neither a GUI dependency nor a threading runtime.
pub struct AnnotationEngine<S: AnnotationStore> {
    store: S,
    data: DocumentData,
    last_saved_revision: Option<Revision>,
    /// The pages added since the document was imported.
    adopted: Vec<AdoptedPages>,
    /// What accepted commands changed since it was last taken.
    edit: AnnotationEdit,
}

impl<S: AnnotationStore> AnnotationEngine<S> {
    /// Create an empty schema-six document at revision zero with both next IDs one.
    ///
    /// Reject an empty document identity. Creation performs no storage I/O;
    /// zero-page documents are allowed but cannot receive annotations.
    /// `document` supplies immutable host identity and page count; `store` is
    /// retained for explicit load/save calls. This function does not panic.
    ///
    /// # Errors
    /// Returns [`ValidationError::EmptyDocumentId`] for an empty identity.
    pub fn new(document: DocumentDescriptor, store: S) -> Result<Self, CoreError<S::Error>> {
        if document.id.0.is_empty() {
            return Err(ValidationError::EmptyDocumentId.into());
        }
        Ok(Self {
            store,
            data: DocumentData {
                schema_version: SCHEMA_VERSION,
                document,
                revision: Revision(0),
                next_annotation_id: 1,
                next_field_id: 1,
                fields: Vec::new(),
                annotations: Vec::new(),
            },
            last_saved_revision: None,
            adopted: Vec::new(),
            edit: AnnotationEdit::default(),
        })
    }

    /// Load a complete sidecar and validate it before replacing live state.
    ///
    /// Check schema six, exact document identity and page count, unique annotation
    /// and field IDs, both allocation counters, page indices, all payloads, and
    /// widget bindings. Reject older schemas; conversion is future migration work.
    /// Incomplete required fields and initially unselected radios are valid.
    /// Success marks the
    /// loaded revision saved. Missing, malformed, or invalid data leaves all
    /// live state unchanged. This explicit operation discards pending edits only
    /// on success; the host decides when requesting such a reload is appropriate.
    ///
    /// # Errors
    /// Returns storage, missing-sidecar, serialization, schema, descriptor, or
    /// validation errors (including missing referenced fields). It does not panic.
    pub fn load(&mut self) -> Result<(), CoreError<S::Error>> {
        let bytes = self
            .store
            .load(&self.data.document.id)
            .map_err(CoreError::Storage)?
            .ok_or(CoreError::SidecarMissing)?;
        // Read the version before schema-specific fields: older schemas have different fields.
        #[derive(serde::Deserialize)]
        struct Version {
            schema_version: u32,
        }
        let version: Version = serde_json::from_slice(&bytes)?;
        if version.schema_version != SCHEMA_VERSION {
            return Err(CoreError::UnsupportedSchema(version.schema_version));
        }
        let data: DocumentData = serde_json::from_slice(&bytes)?;
        if data.document != self.data.document {
            return Err(CoreError::DocumentMismatch {
                expected: self.data.document.clone(),
                actual: data.document,
            });
        }
        data.validate()?;
        self.last_saved_revision = Some(data.revision);
        self.data = data;
        self.adopted.clear();
        self.edit = AnnotationEdit::default();
        Ok(())
    }

    /// Atomically validate and apply a semantic command, returning its event.
    ///
    /// Reject stale revisions, absent targets, kind changes, invalid resulting
    /// geometry, and counter overflow. Commands never access storage. Core does
    /// not clamp coordinates; translation must leave every result finite.
    ///
    /// Field value commands additionally check kind, read-only status, selection
    /// constraints, and text limits. They leave the configuration alone, which only
    /// [`Operation::ReplaceField`] changes.
    /// Widget replacement changes bounds only, preserving its binding and style;
    /// deleting a widget preserves its field. Deleting a referenced field is rejected. Every accepted field value
    /// command emits all referencing widget IDs, even for equivalent values.
    /// `command` contains the caller's expected revision and complete semantic edit.
    /// The returned event identifies the committed change and its new revision.
    ///
    /// # Errors
    /// Returns the corresponding [`CoreError`] for revision conflicts, missing
    /// targets, prohibited edits, invalid data, or exhausted counters. FreeText
    /// edits reject rich/callout/effect variants; live flags constrain edits and
    /// deletion. Popup references prevent deleting their parent. It does not
    /// panic and performs no storage I/O.
    pub fn dispatch(&mut self, command: AnnotationCommand) -> Result<Event, CoreError<S::Error>> {
        if command.expected_revision != self.data.revision {
            return Err(CoreError::RevisionConflict {
                expected: command.expected_revision,
                actual: self.data.revision,
            });
        }
        let revision = Revision(next_counter(self.data.revision.0)?);
        let mut edit = AnnotationEdit::default();
        edit.keep_targets(&command.operation, &self.data);
        let change = match command.operation {
            Operation::Create { annotation } => self.create_annotation(annotation)?,
            Operation::SetFreeTextText { id, text } => self.set_free_text_text(id, text)?,
            Operation::Translate { id, delta } => self.translate(id, delta)?,
            Operation::ReplaceContent { id, content } => self.replace_content(id, content)?,
            Operation::Delete { id } => self.delete_annotation(id)?,
            Operation::CreateField { field } => self.create_field(field)?,
            Operation::DeleteField { field } => self.delete_field(field)?,
            Operation::ReplaceField { field, definition } => {
                self.replace_field(field, definition, &mut edit)?
            }
            Operation::Calculate => self.calculate(&mut edit),
            Operation::SetHidden { hidden, shown } => self.set_hidden(hidden, shown)?,
            operation @ (Operation::SetText { field, .. }
            | Operation::SetCheckbox { field, .. }
            | Operation::SetCheckboxGroupSelection { field, .. }
            | Operation::SetRadioSelection { field, .. }
            | Operation::SetListSelection { field, .. }
            | Operation::SetComboValue { field, .. }) => self.edit_field(field, operation)?,
        };
        // Equivalent edits also commit: hosts use this revision, not changed-value counts.
        self.data.revision = revision;
        self.edit.append(edit);
        Ok(Event { revision, change })
    }

    /// Takes what accepted commands changed since this was last called, so that it can be
    /// undone with [`Self::exchange`]. Annotations and fields that are as they were then are
    /// left out.
    pub fn take_edit(&mut self) -> AnnotationEdit {
        let mut edit = std::mem::take(&mut self.edit);
        edit.drop_unchanged(&self.data);
        edit
    }

    /// Forgets what was changed until now, which can then not be undone.
    pub(crate) fn forget_edit(&mut self) {
        self.edit = AnnotationEdit::default();
    }

    /// Undoes `edit`, or makes it again if it was undone, and returns the new revision.
    ///
    /// Later edits have to be undone before. The revision advances either way, and identities
    /// of undone creations are not given to other annotations or fields.
    ///
    /// # Errors
    /// Returns [`CoreError::CounterExhausted`] without changing anything when there are no
    /// revisions left.
    pub fn exchange(&mut self, edit: &mut AnnotationEdit) -> Result<Revision, CoreError<S::Error>> {
        self.data.revision = Revision(next_counter(self.data.revision.0)?);
        edit.exchange(&mut self.data, &mut self.adopted);
        Ok(self.data.revision)
    }

    /// Makes room for the annotations of `count` new pages, and returns the number of the first.
    ///
    /// # Errors
    /// Returns [`CoreError::CounterExhausted`] without changing anything when there are too many
    /// pages.
    pub(crate) fn add_pages(&mut self, count: u32) -> Result<u32, CoreError<S::Error>> {
        let first = self.data.document.page_count;
        let page_count = first
            .checked_add(count)
            .ok_or(CoreError::CounterExhausted)?;
        self.edit.keep_pages(first);
        self.adopted.push(AdoptedPages {
            first,
            count,
            annotations: Vec::new(),
            fields: Vec::new(),
            positions: BTreeMap::new(),
        });
        self.data.document.page_count = page_count;
        Ok(first)
    }

    /// Takes the annotations and fields of the pages added last as those that were read.
    /// `position` finds the place of an annotation on its page.
    pub(crate) fn finish_adoption(&mut self, position: impl Fn(AnnotationId) -> Option<usize>) {
        let Some(pages) = self.adopted.last_mut() else {
            return;
        };
        let annotations = self.data.annotations.iter();
        pages.annotations = annotations
            .filter(|annotation| annotation.page.0 >= pages.first)
            .cloned()
            .collect();
        let displayed: BTreeSet<_> = pages
            .annotations
            .iter()
            .filter_map(|annotation| annotation.content.payload.bound_field())
            .collect();
        let fields = self.data.fields.iter();
        pages.fields = fields
            .filter(|field| displayed.contains(&field.id))
            .cloned()
            .collect();
        pages.positions = pages
            .annotations
            .iter()
            .filter_map(|annotation| Some((annotation.id, position(annotation.id)?)))
            .collect();
    }

    /// Changes the annotation `id`, whatever its flags permit. `revise` has to keep it valid.
    pub(crate) fn revise_annotation(
        &mut self,
        id: AnnotationId,
        revise: impl FnOnce(&mut Annotation),
    ) {
        self.edit.keep_annotation(id, &self.data);
        if let Some(annotation) = self.data.annotation_mut(id) {
            revise(annotation);
        }
    }

    /// Changes the content of the field `id`, even if it is read-only. `revise` has to keep it
    /// valid.
    pub(crate) fn revise_field(&mut self, id: FieldId, revise: impl FnOnce(&mut FieldKind)) {
        self.edit.keep_field(id, &self.data);
        if let Some(field) = self.data.field_mut(id) {
            revise(&mut field.definition.content);
        }
    }

    /// Removes `annotations`, whatever their flags permit, and the fields that only they
    /// display. No other annotation may refer to them.
    pub(crate) fn discard(&mut self, annotations: &BTreeSet<AnnotationId>) {
        let mut fields = BTreeSet::new();
        for id in annotations {
            self.edit.keep_annotation(*id, &self.data);
            let annotation = self.data.annotation(*id);
            fields.extend(annotation.and_then(|found| found.content.payload.bound_field()));
        }
        self.data
            .annotations
            .retain(|annotation| !annotations.contains(&annotation.id));
        fields.retain(|field| self.bound_widgets(*field).next().is_none());
        for id in &fields {
            self.edit.keep_field(*id, &self.data);
        }
        self.data.fields.retain(|field| !fields.contains(&field.id));
    }

    /// Runs `create`, restoring the document if it fails, so a group of creations is
    /// adopted whole or not at all. `create` may only append annotations and fields.
    pub(crate) fn append_atomically<T, E>(
        &mut self,
        create: impl FnOnce(&mut Self) -> Result<T, E>,
    ) -> Result<T, E> {
        let revision = self.data.revision;
        let next_annotation_id = self.data.next_annotation_id;
        let next_field_id = self.data.next_field_id;
        let annotations = self.data.annotations.len();
        let fields = self.data.fields.len();
        let result = create(self);
        if result.is_err() {
            self.data.revision = revision;
            self.data.next_annotation_id = next_annotation_id;
            self.data.next_field_id = next_field_id;
            self.data.annotations.truncate(annotations);
            self.data.fields.truncate(fields);
        }
        result
    }

    /// Borrow a read-only view; its lifetime prevents concurrent engine edits.
    pub fn view(&self) -> DocumentView<'_> {
        DocumentView {
            data: &self.data,
            last_saved_revision: self.last_saved_revision,
        }
    }

    /// Copy the current document into an owned snapshot without asserting storage.
    ///
    /// This explicit allocation is suitable for export; use [`Self::view`] for
    /// routine rendering. Even an unchanged saved document yields `Unsaved`
    /// because this operation itself does not acknowledge a storage write.
    pub fn snapshot(&self) -> Snapshot<Unsaved> {
        Snapshot {
            data: self.data.clone(),
            adopted: self.adopted.clone(),
            state: PhantomData,
        }
    }

    /// Serialize schema-six JSON and atomically save the exact current snapshot.
    ///
    /// Only store acknowledgement advances the last-saved revision and produces
    /// a persisted proof. Serialization or storage errors preserve pending edits
    /// and the previous last-saved revision. Later edits do not alter this proof's
    /// data, and make the engine dirty again. An unchanged document may be saved.
    /// Incomplete required fields are saved as drafts without error.
    ///
    /// # Errors
    /// Returns [`CoreError::Serialization`] if encoding fails or
    /// [`CoreError::Storage`] if the store does not acknowledge the write.
    /// This function does not panic.
    pub fn save(&mut self) -> Result<Snapshot<Persisted>, CoreError<S::Error>> {
        let snapshot = self.snapshot();
        let bytes = serde_json::to_vec(snapshot.data())?;
        self.store
            .save(&snapshot.data.document.id, &bytes)
            .map_err(CoreError::Storage)?;
        self.last_saved_revision = Some(snapshot.data.revision);
        Ok(Snapshot {
            data: snapshot.data,
            adopted: snapshot.adopted,
            state: PhantomData,
        })
    }

    /// Borrow an annotation by identity, or report it missing.
    fn annotation(&self, id: AnnotationId) -> Result<&Annotation, CoreError<S::Error>> {
        self.data
            .annotation(id)
            .ok_or(CoreError::MissingAnnotation(id))
    }

    /// Mutably borrow an annotation by identity, or report it missing.
    fn annotation_mut(&mut self, id: AnnotationId) -> Result<&mut Annotation, CoreError<S::Error>> {
        self.data
            .annotation_mut(id)
            .ok_or(CoreError::MissingAnnotation(id))
    }

    /// Borrow a field by identity, or report it missing.
    fn field(&self, id: FieldId) -> Result<&Field, CoreError<S::Error>> {
        self.data.field(id).ok_or(CoreError::MissingField(id))
    }

    /// Mutably borrow a field by identity, or report it missing.
    fn field_mut(&mut self, id: FieldId) -> Result<&mut Field, CoreError<S::Error>> {
        self.data.field_mut(id).ok_or(CoreError::MissingField(id))
    }

    /// Identities of the widgets bound to `field`, in annotation insertion order.
    fn bound_widgets(&self, field: FieldId) -> impl Iterator<Item = AnnotationId> + '_ {
        self.data
            .annotations
            .iter()
            .filter(move |annotation| annotation.content.payload.bound_field() == Some(field))
            .map(|annotation| annotation.id)
    }

    /// Whether any popup names `id` as its parent.
    fn has_popup_child(&self, id: AnnotationId) -> bool {
        self.data
            .annotations
            .iter()
            .any(|annotation| annotation.content.payload.popup_parent() == Some(id))
    }

    /// Validates a draft and inserts it under a newly allocated identity.
    fn create_annotation(
        &mut self,
        annotation: NewAnnotation,
    ) -> Result<Change, CoreError<S::Error>> {
        self.data
            .validate_content(annotation.page, &annotation.content)?;
        let id = AnnotationId(allocate(&mut self.data.next_annotation_id)?);
        self.data.annotations.push(Annotation {
            metadata: annotation.metadata,
            id,
            page: annotation.page,
            content: annotation.content,
            content_edited: false,
        });
        Ok(Change::Created(id))
    }

    /// Replaces the text of an editable, plain FreeText annotation.
    fn set_free_text_text(
        &mut self,
        id: AnnotationId,
        text: String,
    ) -> Result<Change, CoreError<S::Error>> {
        let annotation = self.annotation_mut(id)?;
        let editable = annotation.can_edit_free_text();
        if !matches!(annotation.content.payload, AnnotationKind::FreeText(_)) {
            return Err(CoreError::IncompatibleEdit(id));
        }
        if !editable {
            return Err(CoreError::AnnotationNotEditable(id));
        }
        // Replacing /Contents with encoded PDF bytes is obsolete here: live
        // text is Unicode, and PDF serialization belongs to a future exporter.
        annotation.set_content(AnnotationContent {
            text,
            ..annotation.content.clone()
        });
        Ok(Change::Updated(id))
    }

    /// Moves every geometry point, committing only when the whole move succeeds.
    fn translate(&mut self, id: AnnotationId, delta: Point) -> Result<Change, CoreError<S::Error>> {
        let annotation = self.annotation_mut(id)?;
        if !annotation.metadata.can_translate() {
            return Err(CoreError::AnnotationNotEditable(id));
        }
        let mut content = annotation.content.clone();
        content.translate(delta);
        content.validate()?;
        annotation.set_content(content);
        Ok(Change::Updated(id))
    }

    /// Replaces an annotation's content with content of the same kind.
    ///
    /// Widgets may change bounds only; their binding, style and text are fixed.
    fn replace_content(
        &mut self,
        id: AnnotationId,
        content: AnnotationContent,
    ) -> Result<Change, CoreError<S::Error>> {
        let annotation = self.annotation(id)?;
        let metadata = &annotation.metadata;
        let is_widget = matches!(annotation.content.payload, AnnotationKind::Widget(_));
        if !(metadata.can_translate() && (is_widget || metadata.can_edit_contents())) {
            return Err(CoreError::AnnotationNotEditable(id));
        }
        if [&annotation.content.payload, &content.payload]
            .into_iter()
            .any(|kind| matches!(kind, AnnotationKind::FreeText(value) if !value.is_plain()))
        {
            return Err(CoreError::UnsupportedFreeText(id));
        }
        if std::mem::discriminant(&annotation.content.payload)
            != std::mem::discriminant(&content.payload)
        {
            return Err(CoreError::IncompatibleEdit(id));
        }
        if let (AnnotationKind::Widget(old), AnnotationKind::Widget(new)) =
            (&annotation.content.payload, &content.payload)
        {
            if old != new {
                return Err(CoreError::WidgetRebindingNotAllowed(id));
            }
            if annotation.content.style != content.style || annotation.content.text != content.text
            {
                return Err(CoreError::IncompatibleEdit(id));
            }
        }
        self.data.validate_content(annotation.page, &content)?;
        if content.payload.popup_parent() == Some(id) {
            return Err(CoreError::InvalidPopupParent(id));
        }
        self.annotation_mut(id)?.set_content(content);
        Ok(Change::Updated(id))
    }

    /// Removes a deletable annotation that no popup references.
    fn delete_annotation(&mut self, id: AnnotationId) -> Result<Change, CoreError<S::Error>> {
        if !self.annotation(id)?.metadata.can_delete() {
            return Err(CoreError::AnnotationNotEditable(id));
        }
        if self.has_popup_child(id) {
            return Err(CoreError::AnnotationInUse(id));
        }
        self.data
            .annotations
            .retain(|annotation| annotation.id != id);
        Ok(Change::Deleted(id))
    }

    /// Validates a field definition and inserts it under a newly allocated identity.
    fn create_field(&mut self, field: NewField) -> Result<Change, CoreError<S::Error>> {
        field.validate()?;
        let id = FieldId(allocate(&mut self.data.next_field_id)?);
        self.data.fields.push(Field {
            id,
            definition: field,
        });
        Ok(Change::FieldCreated(id))
    }

    /// Replaces the definition of the field `id`, keeping the fields this changes in `edit`.
    fn replace_field(
        &mut self,
        id: FieldId,
        definition: NewField,
        edit: &mut AnnotationEdit,
    ) -> Result<Change, CoreError<S::Error>> {
        let fields = self.data.with_definition(id, definition)?;
        for (before, after) in self.data.fields.iter().zip(&fields) {
            if before != after {
                edit.keep_field(before.id, &self.data);
            }
        }
        self.data.fields = fields;
        let widgets = self.bound_widgets(id).collect();
        Ok(Change::FieldUpdated { field: id, widgets })
    }

    /// Updates the values of calculated fields, keeping those that change in `edit`.
    fn calculate(&mut self, edit: &mut AnnotationEdit) -> Change {
        let mut fields = Vec::new();
        for CalculatedValue { field, content } in
            FieldCalculator::new(&self.data.fields).outdated_values()
        {
            edit.keep_field(field, &self.data);
            if let Some(calculated) = self.data.field_mut(field) {
                calculated.definition.content = content;
                fields.push(field);
            }
        }
        let widgets = fields.iter().flat_map(|field| self.bound_widgets(*field));
        Change::FieldsCalculated {
            widgets: widgets.collect(),
            fields,
        }
    }

    /// Removes a field that no widget is bound to.
    fn delete_field(&mut self, field: FieldId) -> Result<Change, CoreError<S::Error>> {
        self.field(field)?;
        if self.bound_widgets(field).next().is_some() {
            return Err(CoreError::FieldInUse(field));
        }
        self.data.fields.retain(|candidate| candidate.id != field);
        Ok(Change::FieldDeleted(field))
    }

    /// Sets the hidden flag of `hidden` and clears it on `shown`, once every
    /// annotation is known to exist.
    fn set_hidden(
        &mut self,
        hidden: Vec<AnnotationId>,
        shown: Vec<AnnotationId>,
    ) -> Result<Change, CoreError<S::Error>> {
        for id in hidden.iter().chain(&shown) {
            self.annotation(*id)?;
        }
        for annotation in &mut self.data.annotations {
            if hidden.contains(&annotation.id) {
                annotation.metadata.flags.insert(AnnotationFlags::HIDDEN);
            } else if shown.contains(&annotation.id) {
                annotation.metadata.flags.remove(AnnotationFlags::HIDDEN);
            }
        }
        Ok(Change::VisibilityUpdated {
            annotations: hidden.into_iter().chain(shown).collect(),
        })
    }

    fn edit_field(
        &mut self,
        id: FieldId,
        operation: Operation,
    ) -> Result<Change, CoreError<S::Error>> {
        let field = self.field_mut(id)?;
        if field.definition.read_only {
            return Err(CoreError::ReadOnlyField(id));
        }
        // Configuration is already validated and immutable. Validate only the
        // proposed value, borrowing options instead of cloning their labels/exports.
        match (&mut field.definition.content, operation) {
            (FieldKind::Text(text), Operation::SetText { value, .. }) => {
                text.validate_value(&value)?;
                text.value = value;
            }
            (
                FieldKind::CheckboxGroup(group),
                Operation::SetCheckboxGroupSelection { selected, .. },
            ) => {
                group.validate_value(&selected)?;
                group.selected = selected;
            }
            (FieldKind::Checkbox(checkbox), Operation::SetCheckbox { checked, .. }) => {
                checkbox.checked = checked
            }
            (FieldKind::Radio(radio), Operation::SetRadioSelection { selected, .. }) => {
                if selected.is_none() && radio.selected.is_some() && !radio.allow_clear {
                    return Err(CoreError::RadioClearNotAllowed(id));
                }
                radio.validate_value(&selected)?;
                radio.selected = selected;
            }
            (FieldKind::ListBox(list), Operation::SetListSelection { selection, .. }) => {
                list.validate_value(&selection)?;
                list.selection = selection;
            }
            (FieldKind::ComboBox(combo), Operation::SetComboValue { value, .. }) => {
                combo.validate_value(&value)?;
                combo.value = value
            }
            _ => return Err(CoreError::IncompatibleFieldCommand(id)),
        }
        // Shared fields obsolete copying /V into every widget; events refresh all views.
        let widgets = self.bound_widgets(id).collect();
        Ok(Change::FieldUpdated { field: id, widgets })
    }
}

/// Return the successor of an allocation counter, or report it exhausted.
fn next_counter<E: std::error::Error + 'static>(value: u32) -> Result<u32, CoreError<E>> {
    value.checked_add(1).ok_or(CoreError::CounterExhausted)
}

/// Take the counter's current value as a new identity and advance it past that value.
/// An exhausted counter is left unchanged.
fn allocate<E: std::error::Error + 'static>(counter: &mut u32) -> Result<u32, CoreError<E>> {
    let id = *counter;
    *counter = next_counter(id)?;
    Ok(id)
}
