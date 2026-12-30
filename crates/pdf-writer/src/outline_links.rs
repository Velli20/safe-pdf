//! The entries that link the bookmarks of a document to each other.

use pdf_document::stored_outline::StoredBookmark;
use pdf_object_reader::{
    dictionary::Dictionary, object_id::ObjectId, object_variant::ObjectVariant,
};

/// Links bookmarks to those around them.
pub(crate) struct OutlineLinker {
    /// The object above all bookmarks.
    pub(crate) root: ObjectId,
    /// The bookmarks, each after the one above it, and in order among those with the same
    /// parent.
    pub(crate) bookmarks: Vec<StoredBookmark>,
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

/// The links of all bookmarks.
struct OutlineLinks {
    /// Those of the object above all bookmarks.
    root: BookmarkLinks,
    /// Those of each bookmark.
    bookmarks: Vec<BookmarkLinks>,
}

impl OutlineLinker {
    /// Brings the entries of the bookmarks and `root_entries`, those of the object above them,
    /// up to date. Returns the bookmarks.
    pub(crate) fn link(self, root_entries: &mut Dictionary) -> Vec<StoredBookmark> {
        let mut links = OutlineLinks {
            root: BookmarkLinks::default(),
            bookmarks: vec![BookmarkLinks::default(); self.bookmarks.len()],
        };
        links.connect_below(&self.bookmarks);
        links.connect_previous(&self.bookmarks);

        root_entries.insert(b"Type", ObjectVariant::name_from_bytes(b"Outlines"));
        links.root.link(root_entries, true);

        let objects: Vec<_> = self
            .bookmarks
            .iter()
            .map(|bookmark| bookmark.object)
            .collect();
        let mut bookmarks = self.bookmarks;
        for (bookmark, links) in bookmarks.iter_mut().zip(&links.bookmarks) {
            let parent = bookmark.parent.and_then(|parent| objects.get(parent));
            let parent = parent.copied().unwrap_or(self.root);
            links.link(&mut bookmark.entries, bookmark.is_expanded);
            bookmark
                .entries
                .insert(b"Parent", ObjectVariant::Reference(parent));
        }
        bookmarks
    }
}

impl OutlineLinks {
    /// Finds the next bookmark of each one, and the ends and number of those below it.
    fn connect_below(&mut self, bookmarks: &[StoredBookmark]) {
        // From the last, so that what is below a bookmark is counted before it is.
        for (index, bookmark) in bookmarks.iter().enumerate().rev() {
            let shown = self.bookmarks.get(index).map_or(0, |own| own.shown);
            let below = if bookmark.is_expanded { shown } else { 0 };
            let parent = match bookmark.parent {
                Some(parent) => self.bookmarks.get_mut(parent),
                None => Some(&mut self.root),
            };
            let Some(parent) = parent else {
                continue;
            };
            let next = parent.first.replace(bookmark.object);
            parent.last.get_or_insert(bookmark.object);
            parent.shown = parent.shown.saturating_add(below).saturating_add(1);
            if let Some(own) = self.bookmarks.get_mut(index) {
                own.next = next;
            }
        }
    }

    /// Finds the previous bookmark of each one.
    fn connect_previous(&mut self, bookmarks: &[StoredBookmark]) {
        // The same bookmark is the last seen of its parent when the next one is reached.
        let mut last_seen = vec![None; bookmarks.len()];
        let mut last_top_level = None;
        for (bookmark, own) in bookmarks.iter().zip(&mut self.bookmarks) {
            let seen = match bookmark.parent {
                Some(parent) => last_seen.get_mut(parent),
                None => Some(&mut last_top_level),
            };
            if let Some(seen) = seen {
                own.previous = seen.replace(bookmark.object);
            }
        }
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
