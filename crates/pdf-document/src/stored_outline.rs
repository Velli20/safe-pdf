//! The bookmarks of a document as they are stored.

use std::collections::BTreeSet;

use pdf_object_reader::{
    ObjectReader, ObjectSource, dictionary::Dictionary, object_id::ObjectId,
    object_variant::ObjectVariant,
};

/// A bookmark with every entry it has.
pub struct StoredBookmark {
    /// The object holding it.
    pub object: ObjectId,
    /// The index of the bookmark above; `None` at the top level.
    pub parent: Option<usize>,
    /// The entries.
    pub entries: Dictionary,
    /// Whether the bookmarks below are shown when the document opens.
    pub is_expanded: bool,
}

/// A bookmark that has not been read yet.
struct PendingBookmark {
    /// The object holding it.
    object: ObjectId,
    /// The index of the bookmark above.
    parent: Option<usize>,
}

/// The bookmarks of a document.
#[derive(Default)]
pub struct StoredOutline {
    /// The object above all bookmarks, if the document has one.
    pub root: Option<ObjectId>,
    /// Its entries.
    pub entries: Dictionary,
    /// The bookmarks, each after the one above it, and in order among those with the same
    /// parent.
    pub bookmarks: Vec<StoredBookmark>,
}

impl StoredOutline {
    /// Reads the bookmarks of the document with the entries `catalog`. What is damaged is left
    /// out, and a bookmark that is linked to more than once is only listed the first time.
    pub fn read<S: ObjectSource>(reader: &ObjectReader<S>, catalog: &Dictionary) -> Self {
        let entries: Option<Dictionary> = reader.lenient(catalog, b"Outlines");
        let root = match catalog.get(b"Outlines") {
            Some(ObjectVariant::Reference(id)) if entries.is_some() => Some(*id),
            _ => None,
        };
        let entries = entries.unwrap_or_default();

        let mut bookmarks: Vec<StoredBookmark> = Vec::new();
        // A damaged bookmark can lead back to the root, which is none itself.
        let mut visited = BTreeSet::from_iter(root.map(|root| root.number));
        let mut pending = Vec::new();
        if let Some(ObjectVariant::Reference(first)) = entries.get(b"First") {
            pending.push(PendingBookmark {
                object: *first,
                parent: None,
            });
        }
        while let Some(PendingBookmark { object, parent }) = pending.pop() {
            if !visited.insert(object.number) {
                continue;
            }
            let Ok(entries) = reader.read_indirect::<Dictionary>(object) else {
                continue;
            };
            if let Some(ObjectVariant::Reference(next)) = entries.get(b"Next") {
                pending.push(PendingBookmark {
                    object: *next,
                    parent,
                });
            }
            if let Some(ObjectVariant::Reference(first)) = entries.get(b"First") {
                pending.push(PendingBookmark {
                    object: *first,
                    parent: Some(bookmarks.len()),
                });
            }
            let count: Option<i64> = reader.lenient(&entries, b"Count");
            bookmarks.push(StoredBookmark {
                object,
                parent,
                entries,
                is_expanded: count.is_some_and(|count| count.is_positive()),
            });
        }
        Self {
            root,
            entries,
            bookmarks,
        }
    }
}
