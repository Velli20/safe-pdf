//! The objects of an existing document with the changes made to it.

use std::{borrow::Cow, collections::BTreeSet, convert::Infallible};

use pdf_document::{document::PdfDocument, document_destinations::DocumentDestinations};
use pdf_object_reader::{
    ObjectReadError, ObjectReader, ObjectSource, dictionary::Dictionary, object_id::ObjectId,
    object_kind::ObjectKind, object_variant::ObjectVariant, pdf_object::PdfObject,
};
use pdf_object_writer::ObjectStore;

use crate::{error::DocumentEditResult, field_ancestry::FieldAncestry, stored_field::StoredField};

/// The places in an edited document.
pub type EditedPlaces<'a> = DocumentDestinations<'a, EditedObjects<'a>>;

/// Looks objects up among the changed ones first, then in the source document.
///
/// Generations are ignored, as they are when the document is read.
#[derive(Clone, Copy)]
pub struct EditedObjects<'a> {
    /// The document as it was read.
    document: &'a PdfDocument,
    /// The added and changed objects.
    changed: &'a ObjectStore,
    /// Objects that are only written once editing ends, as they would be written now.
    pending: Option<&'a ObjectStore>,
}

impl<'a> EditedObjects<'a> {
    /// Combines `document` with the objects in `changed`.
    pub fn new(document: &'a PdfDocument, changed: &'a ObjectStore) -> Self {
        Self {
            document,
            changed,
            pending: None,
        }
    }

    /// Also looks in `pending`, before anywhere else.
    pub fn with_pending(self, pending: &'a ObjectStore) -> Self {
        Self {
            pending: Some(pending),
            ..self
        }
    }

    /// A reader of the document's current state. It caches what it reads, so it must not be
    /// kept across changes, which the borrow of the changed objects ensures.
    pub fn reader(self) -> ObjectReader<Self> {
        ObjectReader::new(self)
    }

    /// The object `number`, or `None` when there is none.
    pub fn get(self, number: u32) -> Option<&'a ObjectVariant> {
        self.pending
            .and_then(|pending| pending.get(number))
            .or_else(|| self.changed.get(number))
            .or_else(|| self.document.objects().source().get(number))
    }

    /// The numbers of all objects.
    pub fn numbers(self) -> BTreeSet<u32> {
        let source = self.document.objects().source().map.keys().copied();
        let changed = self.changed.iter().map(|(id, _)| id.number);
        source.chain(changed).collect()
    }

    /// Whether there is an object `id` that is not null.
    pub fn has_object(self, id: ObjectId) -> bool {
        let object = self.get(id.number);
        object.is_some_and(|object| *object != ObjectVariant::Null)
    }

    /// The object holding the field that the widget `widget` displays: the widget itself if it
    /// has a name, or nothing readable above it, and the one above otherwise.
    ///
    /// # Errors
    /// Fails when the widget cannot be read.
    pub fn field_of(self, widget: ObjectId) -> DocumentEditResult<ObjectId> {
        let reader = self.reader();
        let node = StoredField::read(widget, &reader)?;
        if node.is_named() {
            return Ok(widget);
        }
        let field = FieldAncestry::above(&node.entries, &reader).next();
        Ok(field.and_then(|field| field.object).unwrap_or(widget))
    }

    /// The object holding the catalog.
    ///
    /// # Errors
    /// Fails when the trailer holds the catalog itself instead of referring to it.
    pub fn catalog_object(self) -> DocumentEditResult<ObjectId> {
        match self.document.origin().trailer().dictionary.get(b"Root") {
            Some(ObjectVariant::Reference(id)) => Ok(*id),
            root => Err(ObjectReadError::TypeMismatch {
                expected: ObjectKind::Reference,
                actual: root.map_or(ObjectKind::Null, ObjectVariant::kind),
            }
            .into()),
        }
    }

    /// The entries of the catalog.
    ///
    /// # Errors
    /// Fails as [`Self::catalog_object`] does, or when the catalog is not a dictionary.
    pub fn catalog(self) -> DocumentEditResult<Dictionary> {
        Ok(self.reader().read_indirect(self.catalog_object()?)?)
    }

    /// The name trees of the catalog, by what they name.
    pub(crate) fn catalog_names(self) -> DocumentEditResult<Dictionary> {
        let catalog = self.catalog()?;
        let names = self.reader().lenient(&catalog, b"Names");
        Ok(names.unwrap_or_default())
    }

    /// The places that links and bookmarks can lead to, on the pages `pages`.
    ///
    /// # Errors
    /// Fails as [`Self::catalog`] does.
    pub fn destinations(
        self,
        pages: impl Into<Cow<'a, [ObjectId]>>,
    ) -> DocumentEditResult<EditedPlaces<'a>> {
        let catalog = self.catalog()?;
        Ok(DocumentDestinations::read(self.reader(), &catalog, pages))
    }
}

impl ObjectSource for EditedObjects<'_> {
    type Error = Infallible;

    fn read_object(&self, id: ObjectId) -> Result<Option<PdfObject>, Self::Error> {
        Ok(self.get(id.number).cloned().map(PdfObject::new))
    }
}
