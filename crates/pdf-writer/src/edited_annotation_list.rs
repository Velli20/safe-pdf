//! Changes to the list of annotations of an existing page.

use pdf_annotation_core::SourceAnnotation;
use pdf_document::document::PdfDocument;
use pdf_object_reader::{
    ObjectReader, ObjectSource, dictionary::Dictionary, object_id::ObjectId,
    object_variant::ObjectVariant, pdf_array::PdfArray,
};

use crate::{
    annotation_object::AnnotationObject, edited_objects::EditedObjects, error::WriteResult,
    object_ref::ObjectRef, object_store::ObjectStore, page::Page,
};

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
    pub(crate) fn load(
        page: ObjectId,
        has_page: bool,
        document: &PdfDocument,
        objects: &ObjectStore,
    ) -> Self {
        let elements = if has_page {
            Self::read_elements(page, &EditedObjects::new(document, objects).reader())
        } else {
            Self::read_elements(page, document.objects())
        };
        let reader = EditedObjects::new(document, objects).reader();
        // The positions of annotations count the ones that were readable when the document
        // was opened.
        let readable = elements
            .iter()
            .enumerate()
            .filter(|(_, element)| reader.read::<SourceAnnotation>(element).is_ok())
            .map(|(index, _)| index)
            .collect();
        Self {
            page,
            has_page,
            elements: elements.into_iter().map(Some).collect(),
            readable,
            changed: false,
        }
    }

    /// The elements of `/Annots`. As when the document is opened, a page whose entry is not
    /// an array has no annotations.
    fn read_elements(
        page: ObjectId,
        reader: &ObjectReader<impl ObjectSource>,
    ) -> Vec<ObjectVariant> {
        reader
            .read_indirect::<Dictionary>(page)
            .and_then(|page| reader.optional::<PdfArray>(&page, b"Annots"))
            .ok()
            .flatten()
            .map(|elements| elements.into_iter().collect())
            .unwrap_or_default()
    }

    /// The page.
    pub(crate) fn page(&self) -> ObjectRef<Page> {
        ObjectRef::from_id(self.page)
    }

    /// The object of the readable annotation at `position`. One stored in the list itself
    /// becomes an object.
    ///
    /// # Errors
    /// Fails when no object numbers are left.
    pub(crate) fn object_at(
        &mut self,
        position: usize,
        objects: &mut ObjectStore,
    ) -> WriteResult<Option<ObjectId>> {
        let index = self.readable.get(position);
        let Some(element) = index.and_then(|index| self.elements.get_mut(*index)) else {
            return Ok(None);
        };
        let value = match element {
            Some(ObjectVariant::Reference(id)) => return Ok(Some(*id)),
            Some(value) => value,
            None => return Ok(None),
        };
        let id = objects.allocate()?;
        objects.replace(id, value.clone());
        *value = ObjectVariant::Reference(id);
        self.changed = true;
        Ok(Some(id))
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

    /// Writes the list into its page if it changed.
    ///
    /// # Errors
    /// Fails when the page is not a dictionary.
    pub(crate) fn write(
        self,
        document: &PdfDocument,
        objects: &mut ObjectStore,
    ) -> WriteResult<()> {
        if !self.changed || !self.has_page {
            return Ok(());
        }
        let elements: PdfArray = self.elements.into_iter().flatten().collect();
        objects.edit_dictionary(document, self.page, |page| {
            if elements.is_empty() {
                page.take(b"Annots");
            } else {
                page.insert(b"Annots", ObjectVariant::Array(elements));
            }
        })
    }
}
