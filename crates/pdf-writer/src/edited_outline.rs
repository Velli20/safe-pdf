//! Changes to the bookmarks of an existing document.

use pdf_document::{
    document_destinations::LinkTarget,
    stored_outline::{StoredBookmark, StoredOutline},
};
use pdf_object_reader::{
    dictionary::Dictionary, object_id::ObjectId, object_variant::ObjectVariant,
};

use crate::{
    edited_document::EditedDocument, edited_document::EditedPlaces, error::WriteResult,
    object_copier::ObjectCopier, outline_links::OutlineLinker,
};

/// The entries that link a bookmark to others.
const LINK_ENTRIES: [&[u8]; 6] = [b"Parent", b"Prev", b"Next", b"First", b"Last", b"Count"];

/// The bookmarks of a document.
pub(crate) struct EditedOutline {
    /// The object above all bookmarks, if the document has one.
    root: Option<ObjectId>,
    /// Its entries.
    entries: Dictionary,
    /// The bookmarks, each after the one above it, and in order among those with the same
    /// parent.
    bookmarks: Vec<StoredBookmark>,
}

impl EditedOutline {
    /// Reads the bookmarks of `document`. What is damaged is left out.
    ///
    /// # Errors
    /// Fails when the catalog cannot be read.
    pub(crate) fn read(document: &EditedDocument) -> WriteResult<Self> {
        let StoredOutline {
            root,
            entries,
            bookmarks,
        } = StoredOutline::read(&document.reader(), &document.catalog()?);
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
        destinations: &EditedPlaces<'_>,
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
            self.bookmarks.push(StoredBookmark {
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
        let mut entries = self.entries;
        let linker = OutlineLinker {
            root,
            bookmarks: self.bookmarks,
        };
        for bookmark in linker.link(&mut entries) {
            document.replace_if_changed(bookmark.object, bookmark.entries);
        }
        document.replace_if_changed(root, entries);
        Ok(())
    }
}
