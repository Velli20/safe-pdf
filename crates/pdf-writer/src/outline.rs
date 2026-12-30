//! Bookmarks.

use pdf_annotation_core::pdf_data::AnnotationDestination;
use pdf_document::stored_outline::StoredBookmark;
use pdf_document_edit::outline_links::OutlineLinker;
use pdf_object_reader::{dictionary::Dictionary, object_variant::ObjectVariant};
use pdf_object_writer::{DictionaryEncoder, ObjectRef, ObjectStore, ObjectWriteResult, TextString};

/// The bookmarks of a document.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Outline {
    /// The top-level bookmarks.
    pub items: Vec<OutlineItem>,
}

/// One bookmark of a new document. Those read from a document are
/// [`Bookmark`](pdf_document::document_outline::Bookmark)s.
#[derive(Debug, Clone, PartialEq)]
pub struct OutlineItem {
    /// The text shown.
    pub title: String,
    /// Where it leads.
    pub destination: AnnotationDestination,
    /// Whether its children are shown when the document opens.
    pub expanded: bool,
    /// The bookmarks below it.
    pub children: Vec<OutlineItem>,
}

/// A bookmark that has not been listed yet.
struct PendingItem<'a> {
    /// The bookmark.
    item: &'a OutlineItem,
    /// The index of the bookmark above; `None` at the top level.
    parent: Option<usize>,
}

impl Outline {
    /// Writes the bookmarks, each as an object linked to its neighbors, and returns the
    /// object above them; `None` when there are none.
    ///
    /// # Errors
    /// Fails when a destination cannot be written or no object numbers are left.
    pub(crate) fn write(
        &self,
        objects: &mut ObjectStore,
    ) -> ObjectWriteResult<Option<ObjectRef<Self>>> {
        if self.items.is_empty() {
            return Ok(None);
        }
        let root = objects.reserve()?;
        let linker = OutlineLinker {
            root: root.id(),
            bookmarks: self.store_items(objects)?,
        };
        let mut entries = Dictionary::default();
        for bookmark in linker.link(&mut entries) {
            objects.replace(bookmark.object, ObjectVariant::Dictionary(bookmark.entries));
        }
        objects.replace(root.id(), ObjectVariant::Dictionary(entries));
        Ok(Some(root))
    }

    /// Lists the bookmarks without links, each followed by those below it.
    fn store_items(&self, objects: &mut ObjectStore) -> ObjectWriteResult<Vec<StoredBookmark>> {
        let mut bookmarks = Vec::new();
        // The next one is at the end.
        let mut pending: Vec<_> = self
            .items
            .iter()
            .rev()
            .map(|item| PendingItem { item, parent: None })
            .collect();
        while let Some(PendingItem { item, parent }) = pending.pop() {
            let index = bookmarks.len();
            pending.extend(item.children.iter().rev().map(|item| PendingItem {
                item,
                parent: Some(index),
            }));
            bookmarks.push(StoredBookmark {
                object: objects.allocate()?,
                parent,
                entries: item.entries(objects)?,
                is_expanded: item.expanded,
            });
        }
        Ok(bookmarks)
    }
}

impl OutlineItem {
    /// The entries that do not depend on other bookmarks.
    fn entries(&self, objects: &mut ObjectStore) -> ObjectWriteResult<Dictionary> {
        let mut dictionary = DictionaryEncoder::new(objects);
        dictionary.entry(b"Title", &TextString(&self.title))?;
        dictionary.entry(b"Dest", &self.destination)?;
        Ok(dictionary.into_dictionary())
    }
}
