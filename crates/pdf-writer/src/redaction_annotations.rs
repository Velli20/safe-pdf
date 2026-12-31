//! Redaction of annotations.

use std::collections::BTreeSet;

use pdf_document_edit::{edited_form::EditedForm, edited_objects::EditedObjects};
use pdf_graphics::{ConvexArea, quad::Quad, rect::Rect};
use pdf_object_reader::{
    ObjectAccess, ObjectReader, dictionary::Dictionary, object_id::ObjectId,
    object_kind::ObjectKind, object_variant::ObjectVariant, pdf_array::PdfArray, pdf_name::PdfName,
};

use crate::{
    edited_document::EditedDocument, error::WriteResult, redaction_findings::RedactionFindings,
};

/// The annotations that mark text, whose extent tells how wide it is.
const TEXT_MARKS: [&[u8]; 6] = [
    b"Link",
    b"Highlight",
    b"Underline",
    b"StrikeOut",
    b"Squiggly",
    b"Caret",
];
/// The entries that lead from an annotation to one that belongs to it.
const OWNERS: [&[u8]; 2] = [b"Parent", b"IRT"];
/// The entries that hold the icons of a button.
const ICONS: [&[u8]; 3] = [b"I", b"RI", b"IX"];

/// The annotations of a page with what is removed there.
pub(crate) struct AnnotatedPage {
    /// The object of the page.
    pub(crate) page: ObjectId,
    /// The areas from which all annotations are removed.
    pub(crate) areas: Vec<ConvexArea>,
    /// Where rows of text changed.
    pub(crate) rows: Vec<ConvexArea>,
}

/// Removes annotations.
pub(crate) struct AnnotationRedactor<'a> {
    /// The document.
    pub(crate) document: &'a mut EditedDocument,
    /// The pages.
    pub(crate) pages: &'a [AnnotatedPage],
    /// What was found.
    pub(crate) findings: &'a mut RedactionFindings,
}

impl AnnotationRedactor<'_> {
    /// Removes the annotations in areas and those that mark removed text, with the fields they
    /// display, their replies and popups.
    ///
    /// # Errors
    /// Fails when something cannot be read or written.
    pub(crate) fn remove(&mut self) -> WriteResult<()> {
        let mut removed = BTreeSet::new();
        for page in self.pages {
            let annotations = self.annotations(page.page)?;
            let mut kept = Vec::new();
            let reader = self.document.reader();
            for annotation in annotations.iter() {
                let entries: Dictionary = reader.read(annotation).unwrap_or_default();
                if !page.covers(&entries, &reader) {
                    kept.push(annotation.clone());
                    continue;
                }
                if let Some(id) = reference(annotation) {
                    removed.insert(id);
                } else {
                    let count = &mut self.findings.report.annotations;
                    *count = count.saturating_add(1);
                }
            }
            drop(reader);
            if kept.len() != annotations.len() {
                self.set_annotations(page.page, kept)?;
            }
        }
        if removed.is_empty() {
            return Ok(());
        }
        self.remove_fields(&mut removed)?;
        self.remove_dependents(&mut removed)?;
        for page in self.pages {
            let annotations = self.annotations(page.page)?;
            let is_kept = |annotation: &&ObjectVariant| match annotation {
                ObjectVariant::Reference(id) => !removed.contains(id),
                _ => true,
            };
            let kept: Vec<_> = annotations.iter().filter(is_kept).cloned().collect();
            if kept.len() != annotations.len() {
                self.set_annotations(page.page, kept)?;
            }
        }
        let count = &mut self.findings.report.annotations;
        *count = count.saturating_add(removed.len());
        for annotation in removed {
            let objects = &mut self.document.assets.objects;
            objects.replace(annotation, ObjectVariant::Null);
        }
        Ok(())
    }

    /// The annotations that `page` lists.
    fn annotations(&self, page: ObjectId) -> WriteResult<PdfArray> {
        let reader = self.document.reader();
        let entries: Dictionary = reader.read_indirect(page)?;
        let annotations: Option<PdfArray> = reader.optional(&entries, b"Annots")?;
        Ok(annotations.unwrap_or_else(|| PdfArray::new(Vec::new())))
    }

    /// Makes `page` list `annotations`.
    fn set_annotations(
        &mut self,
        page: ObjectId,
        annotations: Vec<ObjectVariant>,
    ) -> WriteResult<()> {
        self.document.edit_dictionary(page, |entries| {
            entries.insert(b"Annots", ObjectVariant::Array(annotations.into()));
        })
    }

    /// Removes the fields that `removed` display, and adds their other widgets, which show the
    /// same value.
    fn remove_fields(&mut self, removed: &mut BTreeSet<ObjectId>) -> WriteResult<()> {
        let mut form = EditedForm::read(self.document.objects())?;
        let listed = form.nodes(self.document.objects());
        let widgets: Vec<ObjectId> = removed.intersection(&listed).copied().collect();
        let mut fields = BTreeSet::new();
        for widget in widgets {
            let field = self.document.objects().field_of(widget)?;
            if !fields.insert(field) {
                continue;
            }
            let kids = form.members(Some(field), self.document.objects())?;
            removed.extend(kids.iter().filter_map(reference));
            form.remove_field(field, &mut self.document.editor())?;
        }
        for field in &fields {
            let objects = &mut self.document.assets.objects;
            objects.replace(*field, ObjectVariant::Null);
        }
        let count = &mut self.findings.report.fields;
        *count = count.saturating_add(fields.len());
        Ok(form.write(&mut self.document.editor())?)
    }

    /// Adds the popups and replies of `removed`, and those of these.
    fn remove_dependents(&self, removed: &mut BTreeSet<ObjectId>) -> WriteResult<()> {
        let reader = self.document.reader();
        let mut others = Vec::new();
        for page in self.pages {
            for annotation in self.annotations(page.page)?.iter() {
                if let ObjectVariant::Reference(id) = annotation {
                    let entries: Dictionary = reader.read_indirect(*id).unwrap_or_default();
                    others.push(OwnedAnnotation {
                        object: *id,
                        owners: OWNERS
                            .into_iter()
                            .filter_map(|key| entries.reference(key))
                            .collect(),
                    });
                }
            }
        }
        loop {
            let count = removed.len();
            for other in &others {
                if other.owners.iter().any(|owner| removed.contains(owner)) {
                    removed.insert(other.object);
                }
            }
            if removed.len() == count {
                return Ok(());
            }
        }
    }
}

/// An annotation that may belong to others.
struct OwnedAnnotation {
    /// Its object.
    object: ObjectId,
    /// Those it belongs to.
    owners: Vec<ObjectId>,
}

impl AnnotatedPage {
    /// Whether the annotation with `entries` is removed. One whose place is not known is removed
    /// from a page with areas.
    fn covers(&self, entries: &Dictionary, reader: &ObjectReader<EditedObjects<'_>>) -> bool {
        let Some(rect) = reader.lenient::<Rect>(entries, b"Rect") else {
            return !self.areas.is_empty();
        };
        let margin = 0.01;
        let corners = Quad::from(rect.normalized().inset(-margin)).corners;
        if self.areas.iter().any(|area| area.overlaps(&corners)) {
            return true;
        }
        let subtype: Option<PdfName> = reader.lenient(entries, b"Subtype");
        let marks_text = subtype.is_some_and(|subtype| TEXT_MARKS.contains(&subtype.as_bytes()));
        marks_text && self.rows.iter().any(|row| row.overlaps(&corners))
    }
}

/// The form XObjects that annotations of `page` can show: appearances and icons.
///
/// # Errors
/// Fails when the page cannot be read.
pub(crate) fn appearances(
    page: ObjectId,
    reader: &ObjectReader<EditedObjects<'_>>,
) -> WriteResult<BTreeSet<ObjectId>> {
    let entries: Dictionary = reader.read_indirect(page)?;
    let annotations: Option<PdfArray> = reader.optional(&entries, b"Annots")?;
    let mut found = BTreeSet::new();
    for annotation in annotations.into_iter().flatten() {
        let entries: Dictionary = reader.read(&annotation).unwrap_or_default();
        let shown: Dictionary = reader.lenient(&entries, b"AP").unwrap_or_default();
        for (_, appearance) in shown.iter() {
            add_forms(appearance, reader, &mut found);
        }
        let button: Dictionary = reader.lenient(&entries, b"MK").unwrap_or_default();
        for icon in ICONS.into_iter().filter_map(|key| button.get(key)) {
            add_forms(icon, reader, &mut found);
        }
    }
    Ok(found)
}

/// Adds `appearance`, or the ones for each state that it has.
fn add_forms(
    appearance: &ObjectVariant,
    reader: &ObjectReader<EditedObjects<'_>>,
    found: &mut BTreeSet<ObjectId>,
) {
    if is_form(appearance, reader) {
        found.extend(reference(appearance));
        return;
    }
    let states: Dictionary = reader.read(appearance).unwrap_or_default();
    let states = states.iter().filter(|(_, state)| is_form(state, reader));
    found.extend(states.filter_map(|(_, state)| reference(state)));
}

/// Whether `value` is a stream.
fn is_form(value: &ObjectVariant, reader: &ObjectReader<EditedObjects<'_>>) -> bool {
    let resolved = reader.session().resolve(value);
    resolved.is_ok_and(|resolved| resolved.kind() == ObjectKind::Stream)
}

/// The object that `value` refers to.
fn reference(value: &ObjectVariant) -> Option<ObjectId> {
    match value {
        ObjectVariant::Reference(id) => Some(*id),
        _ => None,
    }
}
