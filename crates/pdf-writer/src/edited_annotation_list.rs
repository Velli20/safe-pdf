//! Changes to the list of annotations of an existing page.

use std::collections::BTreeSet;

use pdf_annotation_core::SourceAnnotation;
use pdf_object_reader::{
    FromPdfObject, ObjectAccess, ObjectContext, ReadResult, object_id::ObjectId,
    object_variant::ObjectVariant, pdf_array::PdfArray,
};
use pdf_object_writer::ObjectRef;

use crate::{
    annotation_object::AnnotationObject, edited_document::EditedDocument, error::WriteResult,
    page::Page,
};

/// The elements of the `/Annots` of a page. As when the document is opened, a page whose entry
/// is not an array has none.
#[derive(Default)]
struct ListedAnnotations {
    /// The elements.
    elements: PdfArray,
}

impl FromPdfObject for ListedAnnotations {
    fn from_pdf_object(context: ObjectContext<'_, impl ObjectAccess + ?Sized>) -> ReadResult<Self> {
        let mut page = context.dictionary()?;
        Ok(Self {
            elements: page.lenient(b"Annots").unwrap_or_default(),
        })
    }
}

/// The annotations of a page.
pub(crate) struct EditedAnnotationList {
    /// The page.
    page: ObjectId,
    /// Whether the document still has the page.
    pub(crate) has_page: bool,
    /// The elements of `/Annots`; `None` for removed ones, so that the others keep their
    /// index.
    elements: Vec<Option<ObjectVariant>>,
    /// The indices of the elements that are readable annotations.
    readable: Vec<usize>,
    /// Whether the list differs from the one in the source document.
    changed: bool,
}

impl EditedAnnotationList {
    /// Reads the annotations of `page`. Those of a removed page are read as well, since they
    /// may display fields the document keeps.
    pub(crate) fn load(page: ObjectId, has_page: bool, document: &EditedDocument) -> Self {
        let reader = document.reader();
        let source = document.source.objects();
        let listed: ReadResult<ListedAnnotations> = if has_page {
            reader.read_indirect(page)
        } else {
            source.read_indirect(page)
        };
        let elements = listed.unwrap_or_default().elements;
        // The positions of annotations count the ones that were readable when the document
        // was opened. Those of a removed page can be gone since.
        let is_readable = |element: &ObjectVariant| {
            let annotation: ReadResult<SourceAnnotation> = if has_page {
                reader.read(element)
            } else {
                source.read(element)
            };
            annotation.is_ok()
        };
        let readable = elements
            .iter()
            .enumerate()
            .filter(|(_, element)| is_readable(element))
            .map(|(index, _)| index)
            .collect();
        let is_gone = |element: &ObjectVariant| match element {
            ObjectVariant::Reference(id) => !document.objects().has_object(*id),
            _ => false,
        };
        Self {
            page,
            has_page,
            elements: elements
                .into_iter()
                .map(|element| (!is_gone(&element)).then_some(element))
                .collect(),
            readable,
            changed: false,
        }
    }

    /// The page.
    pub(crate) fn page(&self) -> ObjectRef<Page> {
        ObjectRef::from_id(self.page)
    }

    /// The element that is the readable annotation at `position`, unless it was removed.
    pub(crate) fn element_at(&self, position: usize) -> Option<&ObjectVariant> {
        let index = self.readable.get(position)?;
        self.elements.get(*index)?.as_ref()
    }

    /// Lists the object `id` in the place of the readable annotation at `position`.
    pub(crate) fn refer_to(&mut self, position: usize, id: ObjectId) {
        let index = self.readable.get(position);
        if let Some(element) = index.and_then(|index| self.elements.get_mut(*index)) {
            *element = Some(ObjectVariant::Reference(id));
            self.changed = true;
        }
    }

    /// Lists `annotation` above the others.
    pub(crate) fn append(&mut self, annotation: ObjectRef<AnnotationObject>) {
        self.elements
            .push(Some(ObjectVariant::Reference(annotation.id())));
        self.changed = true;
    }

    /// Lists `replacement` in the place of the annotation `id`.
    pub(crate) fn replace(&mut self, id: ObjectId, replacement: ObjectId) {
        for element in self.elements.iter_mut().flatten() {
            if *element == ObjectVariant::Reference(id) {
                *element = ObjectVariant::Reference(replacement);
                self.changed = true;
            }
        }
    }

    /// Unlists the annotation `id`.
    pub(crate) fn remove(&mut self, id: ObjectId) {
        for element in &mut self.elements {
            if *element == Some(ObjectVariant::Reference(id)) {
                *element = None;
                self.changed = true;
            }
        }
    }

    /// The elements that are listed.
    pub(crate) fn elements(&self) -> impl Iterator<Item = &ObjectVariant> {
        self.elements.iter().flatten()
    }

    /// Unlists the elements that `keeps` does not keep, and those that are gone from the document.
    pub(crate) fn retain(&mut self, mut keeps: impl FnMut(&ObjectVariant) -> bool) {
        for listed in &mut self.elements {
            *listed = listed.take().filter(&mut keeps);
            self.changed |= listed.is_none();
        }
    }

    /// Puts the annotations `order` in that order, in the places they have together. The others
    /// stay where they are.
    pub(crate) fn reorder(&mut self, order: &[ObjectId]) {
        let mut seen = BTreeSet::new();
        let order = order.iter().filter(|id| seen.insert(**id));
        let listed: Vec<_> = order
            .map(|id| Some(ObjectVariant::Reference(*id)))
            .filter(|id| self.elements.contains(id))
            .collect();
        let mut places = self.elements.iter_mut();
        for id in &listed {
            let place = places.find(|element| listed.contains(element));
            if let Some(place) = place.filter(|place| *place != id) {
                place.clone_from(id);
                self.changed = true;
            }
        }
    }

    /// Writes the list into its page if it changed.
    ///
    /// # Errors
    /// Fails when the page is not a dictionary.
    pub(crate) fn write(self, document: &mut EditedDocument) -> WriteResult<()> {
        if !self.changed || !self.has_page {
            return Ok(());
        }
        let elements: PdfArray = self.elements.into_iter().flatten().collect();
        document.edit_dictionary(self.page, |page| {
            if elements.is_empty() {
                page.take(b"Annots");
            } else {
                page.insert(b"Annots", ObjectVariant::Array(elements));
            }
        })
    }
}
