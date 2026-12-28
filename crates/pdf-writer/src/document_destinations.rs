//! The places in an existing document that links and bookmarks lead to.

use std::{collections::BTreeMap, sync::Arc};

use num_traits::ToPrimitive;
use pdf_object_reader::{
    FromPdfObject, ObjectAccess, ObjectContext, ObjectReader, ReadResult, dictionary::Dictionary,
    object_id::ObjectId, object_variant::ObjectVariant, pdf_array::PdfArray,
};

use crate::{
    edited_document::EditedDocument, edited_objects::EditedObjects, error::WriteResult,
    search_tree::SearchTreeReader,
};

/// A destination as it is stored.
enum StoredPlace {
    /// The name of another one.
    Named(Arc<[u8]>),
    /// A page and what to show of it.
    Explicit(PdfArray),
}

impl FromPdfObject for StoredPlace {
    fn from_pdf_object(context: ObjectContext<'_, impl ObjectAccess + ?Sized>) -> ReadResult<Self> {
        let object = context.object();
        if object.is_array() {
            return Ok(Self::Explicit(context.decode()?));
        }
        if object.is_dictionary() {
            return Ok(Self::Explicit(context.dictionary()?.required(b"D")?));
        }
        Ok(Self::Named(context.decode()?))
    }
}

/// Where a link or bookmark leads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum LinkTarget {
    /// To a page of the document.
    Page(ObjectId),
    /// To a place the document does not have.
    Missing,
    /// To no place in the document. It may do something else.
    Other,
}

/// Finds the pages that destinations refer to.
pub(crate) struct DocumentDestinations<'a> {
    /// The document.
    reader: ObjectReader<EditedObjects<'a>>,
    /// The destinations with a name.
    named: BTreeMap<Vec<u8>, ObjectVariant>,
    /// The pages in order, since some documents refer to them by their index.
    pages: &'a [ObjectId],
}

impl<'a> DocumentDestinations<'a> {
    /// Reads the named destinations of `document`, whose pages are `pages`. What is damaged is
    /// left out.
    ///
    /// # Errors
    /// Fails when the catalog cannot be read.
    pub(crate) fn read(document: &'a EditedDocument, pages: &'a [ObjectId]) -> WriteResult<Self> {
        let catalog = document.catalog()?;
        let reader = document.reader();
        let mut named = BTreeMap::new();
        let old: Option<Dictionary> = reader.lenient(&catalog, b"Dests");
        for (name, place) in old.iter().flat_map(Dictionary::iter) {
            named.insert(name.to_vec(), place.clone());
        }
        let names: Option<Dictionary> = reader.lenient(&catalog, b"Names");
        let tree = names.as_ref().and_then(|names| names.get(b"Dests"));
        for pair in SearchTreeReader::new(&reader).read(tree) {
            if let Ok(name) = reader.read::<Arc<[u8]>>(&pair.key) {
                named.insert(name.to_vec(), pair.value);
            }
        }
        Ok(Self {
            reader,
            named,
            pages,
        })
    }

    /// The pages of the document.
    pub(crate) fn pages(&self) -> &'a [ObjectId] {
        self.pages
    }

    /// The entry of `dictionary` that holds a destination in the document, when it is a link, a
    /// bookmark or an action that has one.
    pub(crate) fn place_entry(&self, dictionary: &Dictionary) -> Option<&'static [u8]> {
        let is_name = |key: &[u8], name: &[u8]| {
            dictionary
                .get(key)
                .is_some_and(|value| *value == ObjectVariant::name_from_bytes(name))
        };
        let has_place = is_name(b"Subtype", b"Link") || dictionary.get(b"Title").is_some();
        if has_place && dictionary.get(b"Dest").is_some() {
            return Some(b"Dest");
        }
        let has_place = is_name(b"S", b"GoTo") && dictionary.get(b"D").is_some();
        has_place.then_some(b"D")
    }

    /// The page and view that `destination` stands for, or `None` when the document has no such
    /// place.
    pub(crate) fn explicit(&self, destination: &ObjectVariant) -> Option<PdfArray> {
        let place = match self.reader.read(destination).ok()? {
            StoredPlace::Explicit(place) => place,
            StoredPlace::Named(name) => match self.reader.read(self.named.get(&*name)?).ok()? {
                StoredPlace::Explicit(place) => place,
                StoredPlace::Named(_) => return None,
            },
        };
        let Some(ObjectVariant::Integer(index)) = place.first() else {
            return Some(place);
        };
        let page = self.pages.get(index.to_usize()?)?;
        let view = place.iter().skip(1).cloned();
        Some(
            std::iter::once(ObjectVariant::Reference(*page))
                .chain(view)
                .collect(),
        )
    }

    /// Where the annotation or bookmark with `entries` leads.
    pub(crate) fn target(&self, entries: &Dictionary) -> LinkTarget {
        if let Some(destination) = entries.get(b"Dest") {
            return self.page(destination);
        }
        let Some(action) = self.reader.lenient::<Dictionary>(entries, b"A") else {
            return LinkTarget::Other;
        };
        match self.place_entry(&action).and_then(|key| action.get(key)) {
            Some(destination) => self.page(destination),
            None => LinkTarget::Other,
        }
    }

    /// The page that `destination` is on.
    pub(crate) fn page(&self, destination: &ObjectVariant) -> LinkTarget {
        let place = self.explicit(destination);
        match place.as_ref().and_then(PdfArray::first) {
            Some(ObjectVariant::Reference(page)) => LinkTarget::Page(*page),
            _ => LinkTarget::Missing,
        }
    }
}
