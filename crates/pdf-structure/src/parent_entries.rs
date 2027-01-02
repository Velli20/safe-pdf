//! Reading of the parent tree, which leads from content to its structure elements.

use std::collections::{BTreeMap, HashMap, HashSet};

use num_traits::ToPrimitive;
use pdf_object_reader::{
    FromPdfObject, ObjectAccess, ObjectContext, ObjectReader, ObjectSource, ReadResult,
    object_id::ObjectId, object_variant::ObjectVariant, pdf_array::PdfArray,
    search_tree_reader::SearchTreeReader,
};

/// The key of a page in the parent tree.
struct ContainerKey(Option<i64>);

impl FromPdfObject for ContainerKey {
    fn from_pdf_object(context: ObjectContext<'_, impl ObjectAccess + ?Sized>) -> ReadResult<Self> {
        Ok(Self(context.dictionary()?.lenient(b"StructParents")))
    }
}

/// Marked content of a page.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(crate) struct ContentKey {
    /// The page.
    pub(crate) container: ObjectId,
    /// The marked-content identifier.
    pub(crate) identifier: u32,
}

/// The elements that content belongs to according to the parent tree. Producers get either this
/// or the lists of the elements wrong, so one makes up for the other.
#[derive(Default)]
pub(crate) struct ParentEntries {
    /// The element objects of marked content, by the keys of pages and forms.
    elements: HashMap<i64, PdfArray>,
    /// The keys of pages.
    page_keys: HashSet<i64>,
    /// The number of the element object of each marked content of a page.
    of_content: BTreeMap<ContentKey, u32>,
    /// The pages on which an element object has content with an identifier.
    pages: HashMap<ElementContentKey, ObjectId>,
}

/// Marked content by the element it belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct ElementContentKey {
    /// The number of the element object.
    element: u32,
    /// The marked-content identifier.
    identifier: u32,
}

impl ParentEntries {
    /// Reads the parent tree with the root `root` for the content of `pages`. What is damaged is
    /// left out.
    pub(crate) fn read<S: ObjectSource>(
        root: Option<&ObjectVariant>,
        pages: &[ObjectId],
        reader: &ObjectReader<S>,
    ) -> Self {
        let mut entries = Self::default();
        for pair in SearchTreeReader::new(reader).read(root) {
            let key = reader.read::<i64>(&pair.key);
            // Those of annotations are elements themselves.
            let parents = reader.read::<PdfArray>(&pair.value);
            if let (Ok(key), Ok(parents)) = (key, parents) {
                entries.elements.insert(key, parents);
            }
        }
        for page in pages {
            let ContainerKey(key) = reader.read_indirect(*page).unwrap_or(ContainerKey(None));
            let Some(parents) = key.and_then(|key| entries.elements.get(&key)) else {
                continue;
            };
            entries.page_keys.extend(key);
            for (identifier, element) in parents.iter().enumerate() {
                let (Some(identifier), ObjectVariant::Reference(element)) =
                    (identifier.to_u32(), element)
                else {
                    continue;
                };
                let element = element.number;
                let content = ContentKey {
                    container: *page,
                    identifier,
                };
                entries.of_content.insert(content, element);
                let key = ElementContentKey {
                    element,
                    identifier,
                };
                entries.pages.entry(key).or_insert(*page);
            }
        }
        entries
    }

    /// The elements of the marked content of forms, by their keys.
    pub(crate) fn of_forms(&self) -> impl Iterator<Item = (i64, &PdfArray)> {
        let forms = self.elements.iter();
        forms
            .filter(|(key, _)| !self.page_keys.contains(key))
            .map(|(key, parents)| (*key, parents))
    }

    /// The page that the content `identifier` of the element object `element` is on, which states
    /// `page` for it.
    pub(crate) fn page_of(
        &self,
        element: Option<ObjectId>,
        page: Option<ObjectId>,
        identifier: u32,
    ) -> Option<ObjectId> {
        let element = element.map(|element| element.number);
        let stated = page.map(|container| ContentKey {
            container,
            identifier,
        });
        let known = stated.and_then(|content| self.of_content.get(&content).copied());
        if known.is_some() && known == element {
            return page;
        }
        let other = element.and_then(|element| {
            self.pages.get(&ElementContentKey {
                element,
                identifier,
            })
        });
        other.copied().or(page)
    }

    /// Every marked content of a page, with the number of the element it belongs to.
    pub(crate) fn iter(&self) -> impl Iterator<Item = (ContentKey, u32)> {
        self.of_content
            .iter()
            .map(|(content, element)| (*content, *element))
    }
}
