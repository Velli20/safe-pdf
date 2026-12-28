//! The bookmarks of a document with the places they lead to.

use std::sync::Arc;

use pdf_annotation_core::pdf_data::AnnotationAction;
use pdf_object_reader::{
    FromPdfObject, ObjectAccess, ObjectContext, ObjectSource, ReadResult, dictionary::Dictionary,
    object_variant::ObjectVariant, text_string,
};

use crate::{
    document_destinations::{DocumentDestinations, ResolvedDestination},
    stored_outline::StoredOutline,
};

/// The bookmarks of a document.
///
/// They are a list instead of nested, since damaged files can nest them without limit.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct DocumentOutline {
    /// The bookmarks in the order they are shown: each one is followed by those below it.
    pub items: Vec<Bookmark>,
}

/// A bookmark.
#[derive(Debug, Clone, PartialEq)]
pub struct Bookmark {
    /// The index of the bookmark above, which is less than its own; `None` at the top level.
    pub parent: Option<usize>,
    /// The text shown. It is empty when the document has none that can be read.
    pub title: String,
    /// Whether the bookmarks below are shown when the document opens.
    pub is_expanded: bool,
    /// How the title looks.
    pub style: BookmarkStyle,
    /// Where it leads.
    pub target: BookmarkTarget,
}

/// How the title of a bookmark looks.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
pub struct BookmarkStyle {
    /// The red, green and blue parts of the color, from 0 to 1. Black when the document states
    /// none.
    pub color: [f32; 3],
    /// Whether it is bold.
    pub is_bold: bool,
    /// Whether it is italic.
    pub is_italic: bool,
}

/// Where a bookmark leads.
#[derive(Debug, Clone, PartialEq)]
pub enum BookmarkTarget {
    /// To a place in the document.
    Destination(ResolvedDestination),
    /// To something else, such as a web page.
    Action(AnnotationAction),
    /// Nowhere, or to a place that the document does not have.
    Missing,
}

/// What a bookmark looks like.
struct BookmarkLabel {
    /// The text shown.
    title: String,
    /// How it looks.
    style: BookmarkStyle,
}

impl FromPdfObject for BookmarkLabel {
    fn from_pdf_object(context: ObjectContext<'_, impl ObjectAccess + ?Sized>) -> ReadResult<Self> {
        /// The flag of italic titles.
        const ITALIC: i64 = 1;
        /// The flag of bold titles.
        const BOLD: i64 = 2;

        let mut bookmark = context.dictionary()?;
        let title: Option<Arc<[u8]>> = bookmark.lenient(b"Title");
        let title = title.and_then(|title| text_string::decode(&title).ok());
        let color: Option<Vec<f32>> = bookmark.lenient(b"C");
        let flags: i64 = bookmark.lenient(b"F").unwrap_or_default();
        Ok(Self {
            title: title.unwrap_or_default(),
            style: BookmarkStyle {
                color: color
                    .and_then(|color| color.try_into().ok())
                    .unwrap_or_default(),
                is_bold: flags & BOLD != 0,
                is_italic: flags & ITALIC != 0,
            },
        })
    }
}

impl DocumentOutline {
    /// Reads the bookmarks of the document with the entries `catalog` and the places
    /// `destinations`. What is damaged is left out.
    pub fn read<S: ObjectSource>(
        catalog: &Dictionary,
        destinations: &DocumentDestinations<'_, S>,
    ) -> Self {
        let reader = destinations.reader();
        let stored = StoredOutline::read(reader, catalog);
        let mut items = Vec::with_capacity(stored.bookmarks.len());
        for bookmark in stored.bookmarks {
            let target = BookmarkTarget::read(&bookmark.entries, destinations);
            let label = reader.read(&ObjectVariant::Dictionary(bookmark.entries));
            let BookmarkLabel { title, style } = label.unwrap_or(BookmarkLabel {
                title: String::new(),
                style: BookmarkStyle::default(),
            });
            items.push(Bookmark {
                parent: bookmark.parent,
                title,
                is_expanded: bookmark.is_expanded,
                style,
                target,
            });
        }
        Self { items }
    }
}

impl BookmarkTarget {
    /// Finds where the bookmark with `entries` leads.
    fn read<S: ObjectSource>(
        entries: &Dictionary,
        destinations: &DocumentDestinations<'_, S>,
    ) -> Self {
        let resolve = |destination| {
            destinations
                .resolve_stored(destination)
                .map_or(Self::Missing, Self::Destination)
        };
        if let Some(destination) = entries.get(b"Dest") {
            return resolve(destination);
        }
        let reader = destinations.reader();
        let Some(action) = reader.lenient::<Dictionary>(entries, b"A") else {
            return Self::Missing;
        };
        if let Some(key) = destinations.place_entry(&action)
            && let Some(destination) = action.get(key)
        {
            return resolve(destination);
        }
        reader
            .lenient(entries, b"A")
            .map_or(Self::Missing, Self::Action)
    }
}
