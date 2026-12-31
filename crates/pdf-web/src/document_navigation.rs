//! What the browser host learns about the places that bookmarks and links lead to.

use pdf_annotation_core::pdf_data::AnnotationAction;
use pdf_document::{
    destination_view::{DestinationPoint, DestinationView},
    document_destinations::ResolvedDestination,
    document_outline::{Bookmark, BookmarkStyle, BookmarkTarget, DocumentOutline},
};
use serde::Serialize;

use crate::{
    error::{WebError, WebResult},
    page_order::PageOrder,
    page_renderer::WebPageRenderer,
};

/// A place in the document.
#[derive(Debug, Clone, Serialize)]
pub struct WebDestination {
    /// The number of the page.
    pub page: u32,
    /// What to show of it, in page space.
    pub view: DestinationView,
    /// The point to bring to the upper left corner, in page space; `None` to show the page from
    /// its start.
    pub point: Option<DestinationPoint>,
}

/// A bookmark.
#[derive(Debug, Clone, Serialize)]
pub struct WebBookmark {
    /// The index in the list of the bookmark above, which comes before this one; `None` at the
    /// top level.
    pub parent: Option<usize>,
    /// The text shown.
    pub title: String,
    /// Whether the bookmarks below are shown when the document opens.
    pub is_expanded: bool,
    /// How the title looks.
    pub style: BookmarkStyle,
    /// The place it leads to; `None` when it does something else, or the document has no such
    /// place or not any more.
    pub destination: Option<WebDestination>,
    /// What it does instead of leading to a place in the document.
    pub action: Option<AnnotationAction>,
}

/// Describes places with the numbers of their pages.
pub(crate) struct DestinationMapper<'a> {
    /// The pages in their current order.
    pub(crate) order: &'a PageOrder,
    /// The pages as they are drawn.
    pub(crate) renderer: &'a WebPageRenderer,
}

impl DestinationMapper<'_> {
    /// Describes `destination`, whose page is given by its current index.
    ///
    /// # Errors
    /// Fails when there is no such page.
    pub(crate) fn destination(
        &self,
        destination: ResolvedDestination,
    ) -> WebResult<WebDestination> {
        let ResolvedDestination { page, view } = destination;
        let number = self.order.numbers().get(page);
        let page = *number.ok_or(WebError::InvalidInput("no such page"))?;
        let displayed = self.renderer.page(page)?.page_bounds(None);
        Ok(WebDestination {
            page,
            view,
            point: displayed.and_then(|displayed| view.point(displayed.bounds())),
        })
    }

    /// Describes the bookmarks of `outline`.
    ///
    /// # Errors
    /// Fails when one leads to a page that there is not.
    pub(crate) fn outline(&self, outline: DocumentOutline) -> WebResult<Vec<WebBookmark>> {
        let bookmarks = outline.items.into_iter();
        bookmarks.map(|bookmark| self.bookmark(bookmark)).collect()
    }

    /// Describes `bookmark`.
    fn bookmark(&self, bookmark: Bookmark) -> WebResult<WebBookmark> {
        let Bookmark {
            parent,
            title,
            is_expanded,
            style,
            target,
        } = bookmark;
        let mut described = WebBookmark {
            parent,
            title,
            is_expanded,
            style,
            destination: None,
            action: None,
        };
        match target {
            BookmarkTarget::Destination(place) => {
                described.destination = Some(self.destination(place)?);
            }
            BookmarkTarget::Action(action) => described.action = Some(action),
            BookmarkTarget::Missing => {}
        }
        Ok(described)
    }
}
