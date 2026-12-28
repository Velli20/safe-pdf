//! Changes that the browser host requests to the pages of a document.

use std::collections::BTreeSet;

use pdf_graphics::{QuarterTurn, rect::Rect, transform::Transform};
use pdf_writer::{ChangedPages, DocumentEditor, WriteError, WriteResult};
use serde::{Deserialize, Serialize};

use crate::{
    error::{WebError, WebResult},
    page_order::PageOrder,
};

/// A change to the pages of a document, as the host sends it in JSON.
///
/// Pages are given by their numbers, which [`PageOrder`] describes.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WebPageCommand {
    /// Moves a page.
    Move {
        /// The page.
        page: u32,
        /// The index it has afterwards.
        to: usize,
    },
    /// Turns pages from how they are displayed now.
    Rotate {
        /// The pages.
        pages: BTreeSet<u32>,
        /// The clockwise turn, a multiple of 90.
        degrees: i32,
    },
    /// Shows only a part of a mounted page. The rest stays in the document.
    Crop {
        /// The page.
        page: u32,
        /// The left, top, right and bottom edges of the part in device coordinates.
        bounds: [f32; 4],
    },
    /// Removes pages. Links and bookmarks to them lead nowhere afterwards.
    Remove {
        /// The pages.
        pages: BTreeSet<u32>,
    },
    /// Removes all other pages, with the bookmarks, fields and tags that belong only to them.
    Keep {
        /// The pages.
        pages: BTreeSet<u32>,
    },
}

/// A [`WebPageCommand`] for the document as it was then, with pages given by their index.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum PageArrangement {
    /// Moves a page.
    Move { from: usize, to: usize },
    /// Turns pages.
    Rotate {
        pages: BTreeSet<usize>,
        turn: QuarterTurn,
    },
    /// Shows only the part of a page within `bounds`, in its unrotated coordinates.
    Crop { page: usize, bounds: Rect },
    /// Removes pages.
    Remove { pages: BTreeSet<usize> },
    /// Removes all other pages.
    Keep { pages: BTreeSet<usize> },
}

impl WebPageCommand {
    /// Decodes a command from JSON.
    ///
    /// # Errors
    /// Fails when `json` is not one.
    pub fn from_json(json: &str) -> WebResult<Self> {
        Ok(serde_json::from_str(json)?)
    }

    /// The page whose device coordinates the command uses.
    pub(crate) fn placed_page(&self) -> Option<u32> {
        match self {
            Self::Crop { page, .. } => Some(*page),
            _ => None,
        }
    }

    /// Finds the pages in `order`. `page_to_device` places the [`Self::placed_page`].
    ///
    /// # Errors
    /// Fails when a page was removed or never existed, none are given or would be left, or the
    /// geometry is unusable.
    pub(crate) fn arrangement(
        &self,
        order: &PageOrder,
        page_to_device: Option<&Transform>,
    ) -> WebResult<PageArrangement> {
        Ok(match self {
            Self::Move { page, to } => PageArrangement::Move {
                from: order.position(*page)?,
                to: *to,
            },
            Self::Rotate { pages, degrees } => PageArrangement::Rotate {
                pages: order.positions(pages)?,
                turn: QuarterTurn::from_degrees(*degrees)
                    .ok_or(WebError::InvalidInput("page rotation"))?,
            },
            Self::Crop { page, bounds } => {
                let [left, top, right, bottom] = *bounds;
                let bounds = Rect {
                    left,
                    top,
                    right,
                    bottom,
                };
                let device_to_page = page_to_device
                    .ok_or(WebError::InvalidInput("unmounted page"))?
                    .try_inverse()?;
                PageArrangement::Crop {
                    page: order.position(*page)?,
                    bounds: device_to_page.map_rect(&bounds),
                }
            }
            Self::Remove { pages } => {
                let pages = order.positions(pages)?;
                if pages.len() == order.numbers().len() {
                    return Err(WriteError::NoPagesKept.into());
                }
                PageArrangement::Remove { pages }
            }
            Self::Keep { pages } => PageArrangement::Keep {
                pages: order.positions(pages)?,
            },
        })
    }
}

impl PageArrangement {
    /// Whether this leaves the document as it is.
    pub(crate) fn is_empty(&self) -> bool {
        match self {
            Self::Move { from, to } => from == to,
            Self::Rotate { turn, .. } => *turn == QuarterTurn::None,
            Self::Crop { .. } | Self::Remove { .. } | Self::Keep { .. } => false,
        }
    }

    /// The numbers of the pages that look different afterwards. `order` is that before.
    ///
    /// # Errors
    /// Fails when there is no such page.
    pub(crate) fn redrawn_pages(&self, order: &PageOrder) -> WebResult<BTreeSet<u32>> {
        match self {
            Self::Rotate { pages, .. } => pages.iter().map(|page| order.number(*page)).collect(),
            Self::Crop { page, .. } => Ok(BTreeSet::from([order.number(*page)?])),
            Self::Move { .. } | Self::Remove { .. } | Self::Keep { .. } => Ok(BTreeSet::new()),
        }
    }

    /// Makes the change to the document of `editor`.
    pub(crate) fn apply(&self, editor: &mut DocumentEditor) -> WriteResult<()> {
        match self {
            Self::Move { from, to } => editor.move_page(*from, *to),
            Self::Rotate { pages, turn } => pages
                .iter()
                .try_for_each(|page| editor.rotate_page(*page, *turn)),
            Self::Crop { page, bounds } => editor.crop_page(*page, *bounds),
            // From the last, so that the indices of the others stay the same.
            Self::Remove { pages } => pages
                .iter()
                .rev()
                .try_for_each(|page| editor.remove_page(*page)),
            Self::Keep { pages } => editor.retain_pages(pages),
        }
    }

    /// The pages that making or undoing the change affects.
    pub(crate) fn changed_pages(&self) -> ChangedPages {
        match self {
            Self::Move { from, to } => ChangedPages::moved_from(*from.min(to)),
            Self::Rotate { pages, .. } => pages
                .iter()
                .map(|page| ChangedPages::content(*page))
                .fold(ChangedPages::default(), ChangedPages::and),
            Self::Crop { page, .. } => ChangedPages::content(*page),
            Self::Remove { pages } => {
                ChangedPages::moved_from(pages.first().copied().unwrap_or_default())
            }
            Self::Keep { .. } => ChangedPages::moved_from(0),
        }
    }
}
