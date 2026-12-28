//! Changes to the bookmarks of an existing document.

use std::collections::BTreeSet;

use pdf_object_reader::{
    dictionary::Dictionary, object_id::ObjectId, object_variant::ObjectVariant,
};

use crate::{
    document_destinations::{DocumentDestinations, LinkTarget},
    edited_document::EditedDocument,
    error::WriteResult,
    object_copier::ObjectCopier,
};

/// The entries that link a bookmark to others.
const LINK_ENTRIES: [&[u8]; 6] = [b"Parent", b"Prev", b"Next", b"First", b"Last", b"Count"];

/// A bookmark with every entry it has.
struct EditedBookmark {
    /// The object holding it.
    object: ObjectId,
    /// The index of the bookmark above; `None` at the top level.
    parent: Option<usize>,
    /// The entries. Those that link it to others are brought up to date on writing.
    entries: Dictionary,
    /// Whether the bookmarks below are shown when the document opens.
    is_expanded: bool,
}

/// The bookmarks around one in the hierarchy.
#[derive(Clone, Default)]
struct BookmarkLinks {
    /// The one before it with the same parent.
    previous: Option<ObjectId>,
    /// The one after it with the same parent.
    next: Option<ObjectId>,
    /// The first below it.
    first: Option<ObjectId>,
    /// The last below it.
    last: Option<ObjectId>,
    /// The number shown below it when it is expanded.
    shown: i64,
}

/// A bookmark that has not been read yet.
struct PendingBookmark {
    /// The object holding it.
    object: ObjectId,
    /// The index of the bookmark above.
    parent: Option<usize>,
}

/// The bookmarks of a document.
pub(crate) struct EditedOutline {
    /// The object above all bookmarks, if the document has one.
    root: Option<ObjectId>,
    /// Its entries.
    entries: Dictionary,
    /// The bookmarks, each after the one above it, and in order among those with the same
    /// parent.
    bookmarks: Vec<EditedBookmark>,
}

impl EditedOutline {
    /// Reads the bookmarks of `document`. What is damaged is left out.
    ///
    /// # Errors
    /// Fails when the catalog cannot be read.
    pub(crate) fn read(document: &EditedDocument) -> WriteResult<Self> {
        let catalog = document.catalog()?;
        let reader = document.reader();
        let entries: Option<Dictionary> = reader.lenient(&catalog, b"Outlines");
        let root = match catalog.get(b"Outlines") {
            Some(ObjectVariant::Reference(id)) if entries.is_some() => Some(*id),
            _ => None,
        };
        let entries = entries.unwrap_or_default();

        let mut bookmarks: Vec<EditedBookmark> = Vec::new();
        let mut visited = BTreeSet::new();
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
            bookmarks.push(EditedBookmark {
                object,
                parent,
                entries,
                is_expanded: count.is_some_and(|count| count.is_positive()),
            });
        }
        Ok(Self {
            root,
            entries,
            bookmarks,
        })
    }

    /// The number of bookmarks.
    pub(crate) fn len(&self) -> usize {
        self.bookmarks.len()
    }

    /// Whether there are no bookmarks.
    pub(crate) fn is_empty(&self) -> bool {
        self.bookmarks.is_empty()
    }

    /// Keeps the bookmarks for which `keep` returns `true`, and those above them.
    pub(crate) fn retain(&mut self, keep: impl Fn(&Dictionary) -> bool) {
        let mut kept: Vec<bool> = self
            .bookmarks
            .iter()
            .map(|bookmark| keep(&bookmark.entries))
            .collect();
        for (index, bookmark) in self.bookmarks.iter().enumerate().rev() {
            let is_kept = kept.get(index).copied().unwrap_or_default();
            if is_kept && let Some(parent) = bookmark.parent.and_then(|parent| kept.get_mut(parent))
            {
                *parent = true;
            }
        }

        let mut moved = Vec::with_capacity(kept.len());
        let mut remaining = Vec::new();
        for (mut bookmark, is_kept) in self.bookmarks.drain(..).zip(kept) {
            moved.push(is_kept.then_some(remaining.len()));
            if is_kept {
                let parent = bookmark.parent.and_then(|parent| moved.get(parent));
                bookmark.parent = parent.copied().flatten();
                remaining.push(bookmark);
            }
        }
        self.bookmarks = remaining;
    }

    /// Adds copies of the bookmarks of `other` that lead to pages copied by `copier`, and of
    /// those above them, after the ones there are.
    ///
    /// # Errors
    /// Fails when no object numbers are left.
    pub(crate) fn append(
        &mut self,
        mut other: Self,
        destinations: &DocumentDestinations<'_>,
        copier: &mut ObjectCopier<'_>,
        document: &mut EditedDocument,
    ) -> WriteResult<()> {
        other.retain(|entries| match destinations.target(entries) {
            LinkTarget::Page(page) => copier.copy_of(page).is_some(),
            LinkTarget::Missing | LinkTarget::Other => false,
        });
        let objects = &mut document.assets.objects;
        let start = self.bookmarks.len();
        for mut bookmark in other.bookmarks {
            for key in LINK_ENTRIES {
                bookmark.entries.take(key);
            }
            let is_lost = match destinations.target(&bookmark.entries) {
                LinkTarget::Page(page) => copier.copy_of(page).is_none(),
                LinkTarget::Missing => true,
                LinkTarget::Other => false,
            };
            if is_lost {
                bookmark.entries.take(b"Dest");
                bookmark.entries.take(b"A");
            }
            bookmark.entries.take(b"SE");
            self.bookmarks.push(EditedBookmark {
                object: objects.allocate()?,
                parent: bookmark.parent.map(|parent| parent.saturating_add(start)),
                entries: copier.copy_dictionary(&bookmark.entries, objects)?,
                is_expanded: bookmark.is_expanded,
            });
        }
        Ok(())
    }

    /// Writes the bookmarks that changed, and what leads to them.
    ///
    /// # Errors
    /// Fails when the catalog cannot be read or no object numbers are left.
    pub(crate) fn write(self, document: &mut EditedDocument) -> WriteResult<()> {
        let root = match self.root {
            Some(root) => root,
            None if self.is_empty() => return Ok(()),
            None => {
                let root = document.assets.objects.allocate()?;
                document.edit_catalog(|catalog| {
                    catalog.insert(b"Outlines", ObjectVariant::Reference(root));
                })?;
                root
            }
        };
        let mut links = vec![BookmarkLinks::default(); self.bookmarks.len()];
        let mut top_level = BookmarkLinks::default();
        // From the last, so that what is below a bookmark is counted before it is.
        for (index, bookmark) in self.bookmarks.iter().enumerate().rev() {
            let own = links.get(index).cloned().unwrap_or_default();
            let below = if bookmark.is_expanded { own.shown } else { 0 };
            let parent = match bookmark.parent {
                Some(parent) => links.get_mut(parent),
                None => Some(&mut top_level),
            };
            let Some(parent) = parent else {
                continue;
            };
            let next = parent.first.replace(bookmark.object);
            parent.last.get_or_insert(bookmark.object);
            parent.shown = parent.shown.saturating_add(below).saturating_add(1);
            if let Some(own) = links.get_mut(index) {
                own.next = next;
            }
        }
        // The same bookmark is the last seen of its parent when the next one is reached.
        let mut last_seen = vec![None; self.bookmarks.len()];
        let mut last_top_level = None;
        for (index, bookmark) in self.bookmarks.iter().enumerate() {
            let seen = match bookmark.parent {
                Some(parent) => last_seen.get_mut(parent),
                None => Some(&mut last_top_level),
            };
            if let (Some(seen), Some(own)) = (seen, links.get_mut(index)) {
                own.previous = seen.replace(bookmark.object);
            }
        }

        let parents: Vec<_> = self
            .bookmarks
            .iter()
            .map(|bookmark| bookmark.object)
            .collect();
        for (bookmark, links) in self.bookmarks.into_iter().zip(links) {
            let parent = bookmark.parent.and_then(|parent| parents.get(parent));
            let mut entries = bookmark.entries;
            links.link(&mut entries, bookmark.is_expanded);
            entries.insert(
                b"Parent",
                ObjectVariant::Reference(parent.copied().unwrap_or(root)),
            );
            document.replace_if_changed(bookmark.object, entries);
        }
        let mut entries = self.entries;
        entries.insert(b"Type", ObjectVariant::name_from_bytes(b"Outlines"));
        top_level.link(&mut entries, true);
        document.replace_if_changed(root, entries);
        Ok(())
    }
}

impl BookmarkLinks {
    /// Brings `entries` up to date, for a bookmark that is expanded or not.
    fn link(&self, entries: &mut Dictionary, is_expanded: bool) {
        for (key, object) in [
            (b"Prev".as_slice(), self.previous),
            (b"Next", self.next),
            (b"First", self.first),
            (b"Last", self.last),
        ] {
            match object {
                Some(object) => entries.insert(key, ObjectVariant::Reference(object)),
                None => entries.take(key),
            };
        }
        if self.first.is_none() {
            entries.take(b"Count");
            return;
        }
        // A negative count marks the bookmark as collapsed.
        let count = if is_expanded {
            self.shown
        } else {
            self.shown.saturating_neg()
        };
        entries.insert(b"Count", ObjectVariant::Integer(count));
    }
}
