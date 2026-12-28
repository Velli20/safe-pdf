//! The places in a document that links and bookmarks lead to.

use std::{
    borrow::Cow,
    collections::{BTreeMap, HashMap},
    sync::Arc,
};

use pdf_annotation_core::pdf_data::{
    AnnotationDestination, DestinationTarget, ExplicitDestination,
};
use pdf_object_reader::{
    FromPdfObject, ObjectAccess, ObjectContext, ObjectReader, ObjectSource, ReadResult,
    dictionary::Dictionary, object_id::ObjectId, object_variant::ObjectVariant,
    pdf_array::PdfArray,
};

use crate::{
    destination_view::{DestinationView, ViewOfPage},
    search_tree_reader::SearchTreeReader,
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
pub enum LinkTarget {
    /// To a page of the document.
    Page(ObjectId),
    /// To a place the document does not have.
    Missing,
    /// To no place in the document. It may do something else.
    Other,
}

/// A place in a document.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ResolvedDestination {
    /// The zero-based index of the page.
    pub page: usize,
    /// What to show of it.
    pub view: DestinationView,
}

/// Finds the pages that destinations refer to.
pub struct DocumentDestinations<'a, S> {
    /// The document.
    reader: ObjectReader<S>,
    /// The destinations with a name.
    named: BTreeMap<Vec<u8>, ObjectVariant>,
    /// The pages in order, since some documents refer to them by their index.
    pages: Cow<'a, [ObjectId]>,
    /// The indices of the pages by their object numbers.
    indices: HashMap<u32, usize>,
}

impl<'a, S: ObjectSource> DocumentDestinations<'a, S> {
    /// Reads the named destinations of the document with the entries `catalog`, whose pages are
    /// `pages`. The number of a page that is no object of its own is 0. What is damaged is left
    /// out.
    pub fn read(
        reader: ObjectReader<S>,
        catalog: &Dictionary,
        pages: impl Into<Cow<'a, [ObjectId]>>,
    ) -> Self {
        let mut named = BTreeMap::new();
        let old: Option<Dictionary> = reader.lenient(catalog, b"Dests");
        for (name, place) in old.iter().flat_map(Dictionary::iter) {
            named.insert(name.to_vec(), place.clone());
        }
        let names: Option<Dictionary> = reader.lenient(catalog, b"Names");
        let tree = names.as_ref().and_then(|names| names.get(b"Dests"));
        for pair in SearchTreeReader::new(&reader).read(tree) {
            if let Ok(name) = reader.read::<Arc<[u8]>>(&pair.key) {
                named.insert(name.to_vec(), pair.value);
            }
        }
        let pages = pages.into();
        let mut indices = HashMap::with_capacity(pages.len());
        for (index, page) in pages.iter().enumerate() {
            if page.number != 0 {
                indices.entry(page.number).or_insert(index);
            }
        }
        Self {
            reader,
            named,
            pages,
            indices,
        }
    }

    /// Adds destinations that the catalog does not name yet, or replaces those it does.
    pub fn add_named(&mut self, places: impl IntoIterator<Item = (Vec<u8>, ObjectVariant)>) {
        self.named.extend(places);
    }

    /// The document.
    pub(crate) fn reader(&self) -> &ObjectReader<S> {
        &self.reader
    }

    /// The pages of the document.
    pub fn pages(&self) -> &[ObjectId] {
        &self.pages
    }

    /// The entry of `dictionary` that holds a destination in the document, when it is a link, a
    /// bookmark or an action that has one.
    pub fn place_entry(&self, dictionary: &Dictionary) -> Option<&'static [u8]> {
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

    /// The page and view that `destination` stands for, as they are stored.
    fn stored(&self, destination: &ObjectVariant) -> Option<PdfArray> {
        match self.reader.read(destination).ok()? {
            StoredPlace::Explicit(place) => Some(place),
            StoredPlace::Named(name) => self.stored_as(&name),
        }
    }

    /// The page and view with the name `name`, as they are stored.
    fn stored_as(&self, name: &[u8]) -> Option<PdfArray> {
        match self.reader.read(self.named.get(name)?).ok()? {
            StoredPlace::Explicit(place) => Some(place),
            StoredPlace::Named(_) => None,
        }
    }

    /// The page and view that `destination` stands for, or `None` when the document has no such
    /// place.
    pub fn explicit(&self, destination: &ObjectVariant) -> Option<PdfArray> {
        let place = self.stored(destination)?;
        let Some(ObjectVariant::Integer(index)) = place.first() else {
            return Some(place);
        };
        let page = self.pages.get(usize::try_from(*index).ok()?)?;
        let view = place.iter().skip(1).cloned();
        Some(
            std::iter::once(ObjectVariant::Reference(*page))
                .chain(view)
                .collect(),
        )
    }

    /// Where the annotation or bookmark with `entries` leads.
    pub fn target(&self, entries: &Dictionary) -> LinkTarget {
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
    pub fn page(&self, destination: &ObjectVariant) -> LinkTarget {
        let place = self.explicit(destination);
        match place.as_ref().and_then(PdfArray::first) {
            Some(ObjectVariant::Reference(page)) => LinkTarget::Page(*page),
            _ => LinkTarget::Missing,
        }
    }

    /// The place that `destination`, as an annotation or action states it, stands for. `None`
    /// when the document has no such place.
    pub fn resolve(&self, destination: &AnnotationDestination) -> Option<ResolvedDestination> {
        match destination {
            AnnotationDestination::Named { name } => self.locate(&self.stored_as(name)?),
            AnnotationDestination::Explicit(explicit) => {
                let ViewOfPage { page, view } = ViewOfPage::from(explicit.as_ref());
                let page = self.index(&page)?;
                Some(ResolvedDestination { page, view })
            }
        }
    }

    /// The place that the stored `destination` stands for, or `None` when the document has no
    /// such place.
    pub(crate) fn resolve_stored(
        &self,
        destination: &ObjectVariant,
    ) -> Option<ResolvedDestination> {
        self.locate(&self.stored(destination)?)
    }

    /// The place that the array `place` describes. A damaged view shows the whole page.
    fn locate(&self, place: &PdfArray) -> Option<ResolvedDestination> {
        let page = DestinationTarget::try_from(place.first()?).ok()?;
        let explicit = self
            .reader
            .read::<ExplicitDestination>(&ObjectVariant::Array(place.clone()));
        Some(ResolvedDestination {
            page: self.index(&page)?,
            view: explicit.map_or(DestinationView::Page, |explicit| {
                ViewOfPage::from(&explicit).view
            }),
        })
    }

    /// The index of the page that `target` refers to.
    fn index(&self, target: &DestinationTarget) -> Option<usize> {
        match target {
            DestinationTarget::Reference { number, .. } => self.indices.get(number).copied(),
            DestinationTarget::PageIndex { index } => usize::try_from(*index)
                .ok()
                .filter(|index| *index < self.pages.len()),
            DestinationTarget::Null | DestinationTarget::Dictionary => None,
        }
    }
}
