//! Edits of annotations and fields that can be undone and made again.

use std::{collections::BTreeMap, mem};

use crate::{
    adopted_pages::AdoptedPages,
    commands::Operation,
    fields::{Field, FieldId},
    models::{Annotation, AnnotationId, DocumentData},
};

/// A record of the document with an identity that is never reused.
trait Record: Clone + PartialEq {
    /// The type of its identity.
    type Id: Copy + Ord;

    /// Its identity.
    fn id(&self) -> Self::Id;
}

impl Record for Annotation {
    type Id = AnnotationId;

    fn id(&self) -> AnnotationId {
        self.id
    }
}

impl Record for Field {
    type Id = FieldId;

    fn id(&self) -> FieldId {
        self.id
    }
}

impl Record for AdoptedPages {
    type Id = u32;

    fn id(&self) -> u32 {
        self.first
    }
}

/// Records as they are on the other side of an edit; `None` for those that do not exist there.
struct ReplacedRecords<R: Record>(BTreeMap<R::Id, Option<R>>);

impl<R: Record> Default for ReplacedRecords<R> {
    fn default() -> Self {
        Self(BTreeMap::new())
    }
}

impl<R: Record> ReplacedRecords<R> {
    /// Keeps the record `id` as it is in `live`, unless an earlier state of it is known.
    fn keep(&mut self, id: R::Id, live: Option<&R>) {
        self.0.entry(id).or_insert_with(|| live.cloned());
    }

    /// Adds the records of a later edit, of which earlier states are not known.
    fn append(&mut self, later: Self) {
        for (id, record) in later.0 {
            self.0.entry(id).or_insert(record);
        }
    }

    /// Swaps the records with those in `live`, whose records are in the order of their
    /// identities.
    fn exchange(&mut self, live: &mut Vec<R>) {
        for (id, replaced) in &mut self.0 {
            let position = live.iter().position(|record| record.id() == *id);
            let Some(position) = position else {
                if let Some(record) = replaced.take() {
                    let position = live.partition_point(|other| other.id() < *id);
                    live.insert(position, record);
                }
                continue;
            };
            match (replaced.as_mut(), live.get_mut(position)) {
                (Some(replaced), Some(record)) => mem::swap(replaced, record),
                _ => *replaced = Some(live.remove(position)),
            }
        }
    }
}

/// The annotations and fields that were edited, as they were before.
///
/// Exchanging them with the live ones undoes the edit, and doing so again makes it again. That
/// requires the document to be as it was right after or before the edit.
#[derive(Default)]
pub struct AnnotationEdit {
    /// The annotations.
    annotations: ReplacedRecords<Annotation>,
    /// The fields.
    fields: ReplacedRecords<Field>,
    /// The pages that were adopted.
    pages: ReplacedRecords<AdoptedPages>,
    /// The operations that made the edit, except for adopting pages.
    pub(crate) operations: Vec<Operation>,
}

impl AnnotationEdit {
    /// Whether nothing was edited.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.annotations.0.is_empty() && self.fields.0.is_empty() && self.pages.0.is_empty()
    }

    /// Adds an edit made after this one, so that both are undone together.
    pub fn append(&mut self, later: Self) {
        self.annotations.append(later.annotations);
        self.fields.append(later.fields);
        self.pages.append(later.pages);
        self.operations.extend(later.operations);
    }

    /// Takes the operations that made the edit, in order. Adopting pages is not one of them. They
    /// are not needed to undo the edit or make it again.
    pub fn take_operations(&mut self) -> Vec<Operation> {
        mem::take(&mut self.operations)
    }

    /// Keeps what `operation` is about to change in `data`.
    pub(crate) fn keep_targets(&mut self, operation: &Operation, data: &DocumentData) {
        match operation {
            Operation::Create { .. } => self
                .annotations
                .keep(AnnotationId(data.next_annotation_id), None),
            Operation::CreateField { .. } => self.fields.keep(FieldId(data.next_field_id), None),
            Operation::SetFreeTextText { id, .. }
            | Operation::Translate { id, .. }
            | Operation::ReplaceContent { id, .. }
            | Operation::Delete { id } => self.annotations.keep(*id, data.annotation(*id)),
            Operation::SetHidden { hidden, shown } => {
                for id in hidden.iter().chain(shown) {
                    self.annotations.keep(*id, data.annotation(*id));
                }
            }
            Operation::DeleteField { field }
            | Operation::SetText { field, .. }
            | Operation::SetCheckbox { field, .. }
            | Operation::SetCheckboxGroupSelection { field, .. }
            | Operation::SetRadioSelection { field, .. }
            | Operation::SetListSelection { field, .. }
            | Operation::SetComboValue { field, .. } => {
                self.fields.keep(*field, data.field(*field));
            }
        }
    }

    /// Keeps the annotation `id` of `data`, which is about to change.
    pub(crate) fn keep_annotation(&mut self, id: AnnotationId, data: &DocumentData) {
        self.annotations.keep(id, data.annotation(id));
    }

    /// Keeps the field `id` of `data`, which is about to change.
    pub(crate) fn keep_field(&mut self, id: FieldId, data: &DocumentData) {
        self.fields.keep(id, data.field(id));
    }

    /// Records that the pages from the number `first` on are about to be adopted.
    pub(crate) fn keep_pages(&mut self, first: u32) {
        self.pages.keep(first, None);
    }

    /// Drops what is in `data` as it was before.
    pub(crate) fn drop_unchanged(&mut self, data: &DocumentData) {
        self.annotations
            .0
            .retain(|id, before| data.annotation(*id) != before.as_ref());
        self.fields
            .0
            .retain(|id, before| data.field(*id) != before.as_ref());
    }

    /// Swaps the annotations and fields with those in `data`, and the adopted pages with those in
    /// `adopted`.
    pub(crate) fn exchange(&mut self, data: &mut DocumentData, adopted: &mut Vec<AdoptedPages>) {
        self.annotations.exchange(&mut data.annotations);
        self.fields.exchange(&mut data.fields);
        let page_count = |adopted: &[AdoptedPages]| -> u32 {
            let counts = adopted.iter().map(|pages| pages.count);
            counts.fold(0, u32::saturating_add)
        };
        let opened = data.document.page_count.saturating_sub(page_count(adopted));
        self.pages.exchange(adopted);
        data.document.page_count = opened.saturating_add(page_count(adopted));
    }

    /// Whether the edit changes how the live `annotation` looks, itself or through its field.
    pub(crate) fn affects(&self, annotation: &Annotation) -> bool {
        self.annotations.0.contains_key(&annotation.id)
            || annotation
                .content
                .payload
                .bound_field()
                .is_some_and(|field| self.fields.0.contains_key(&field))
    }

    /// The edited annotations as they are on the other side of the edit.
    pub(crate) fn replaced_annotations(&self) -> impl Iterator<Item = &Annotation> {
        self.annotations.0.values().flatten()
    }
}
