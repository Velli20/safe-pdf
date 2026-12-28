//! What a destination shows of its page.

use pdf_annotation_core::pdf_data::{DestinationTarget, ExplicitDestination};
use pdf_graphics::rect::Rect;

/// What to show of a page, in page space. Coordinates that are `None` stay as they are.
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
#[cfg_attr(feature = "serde", serde(tag = "kind", rename_all = "snake_case"))]
pub enum DestinationView {
    /// A point at the upper left corner of the window.
    Position {
        /// The horizontal coordinate.
        left: Option<f64>,
        /// The vertical coordinate.
        top: Option<f64>,
        /// The magnification, where 1 is the original size.
        zoom: Option<f64>,
    },
    /// The whole page.
    Page,
    /// The width of the page.
    PageWidth {
        /// The coordinate at the upper edge of the window.
        top: Option<f64>,
    },
    /// The height of the page.
    PageHeight {
        /// The coordinate at the left edge of the window.
        left: Option<f64>,
    },
    /// A rectangle.
    Rectangle {
        /// The left edge.
        left: f64,
        /// The lower edge.
        bottom: f64,
        /// The right edge.
        right: f64,
        /// The upper edge.
        top: f64,
    },
    /// All that is drawn on the page.
    Content,
    /// The width of what is drawn on the page.
    ContentWidth {
        /// The coordinate at the upper edge of the window.
        top: Option<f64>,
    },
    /// The height of what is drawn on the page.
    ContentHeight {
        /// The coordinate at the left edge of the window.
        left: Option<f64>,
    },
}

/// A point in page space.
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
pub struct DestinationPoint {
    /// The horizontal coordinate.
    pub x: f64,
    /// The vertical coordinate, which grows upwards.
    pub y: f64,
}

impl DestinationView {
    /// The coordinate at the left edge of the window, if it is stated.
    #[must_use]
    pub fn left(&self) -> Option<f64> {
        match *self {
            Self::Position { left, .. }
            | Self::PageHeight { left }
            | Self::ContentHeight { left } => left,
            Self::Rectangle { left, right, .. } => Some(left.min(right)),
            Self::Page | Self::PageWidth { .. } | Self::Content | Self::ContentWidth { .. } => None,
        }
    }

    /// The coordinate at the upper edge of the window, if it is stated.
    #[must_use]
    pub fn top(&self) -> Option<f64> {
        match *self {
            Self::Position { top, .. } | Self::PageWidth { top } | Self::ContentWidth { top } => {
                top
            }
            Self::Rectangle { bottom, top, .. } => Some(top.max(bottom)),
            Self::Page | Self::PageHeight { .. } | Self::Content | Self::ContentHeight { .. } => {
                None
            }
        }
    }

    /// The point to bring into view on a page with the visible box `bounds`, whose edges stand in
    /// for a coordinate that is not stated. `None` when no coordinate is.
    #[must_use]
    pub fn point(&self, bounds: &Rect) -> Option<DestinationPoint> {
        let left = self.left();
        let top = self.top();
        if left.is_none() && top.is_none() {
            return None;
        }
        let bounds = bounds.normalized();
        Some(DestinationPoint {
            x: left.unwrap_or_else(|| f64::from(bounds.left)),
            // Page space grows upwards, so the greatest coordinate is the upper edge.
            y: top.unwrap_or_else(|| f64::from(bounds.bottom)),
        })
    }
}

/// An explicit destination, divided into its page and view.
pub(crate) struct ViewOfPage {
    /// The page.
    pub(crate) page: DestinationTarget,
    /// What to show of it.
    pub(crate) view: DestinationView,
}

impl From<&ExplicitDestination> for ViewOfPage {
    fn from(destination: &ExplicitDestination) -> Self {
        let (ExplicitDestination::Xyz { page, .. }
        | ExplicitDestination::Fit { page }
        | ExplicitDestination::FitH { page, .. }
        | ExplicitDestination::FitV { page, .. }
        | ExplicitDestination::FitR { page, .. }
        | ExplicitDestination::FitB { page }
        | ExplicitDestination::FitBH { page, .. }
        | ExplicitDestination::FitBV { page, .. }) = destination;
        let view = match *destination {
            ExplicitDestination::Xyz {
                left, top, zoom, ..
            } => DestinationView::Position {
                left,
                top,
                // Zero also stands for the current magnification.
                zoom: zoom.filter(|zoom| *zoom > 0.0),
            },
            ExplicitDestination::Fit { .. } => DestinationView::Page,
            ExplicitDestination::FitH { top, .. } => DestinationView::PageWidth { top },
            ExplicitDestination::FitV { left, .. } => DestinationView::PageHeight { left },
            ExplicitDestination::FitR {
                left,
                bottom,
                right,
                top,
                ..
            } => DestinationView::Rectangle {
                left,
                bottom,
                right,
                top,
            },
            ExplicitDestination::FitB { .. } => DestinationView::Content,
            ExplicitDestination::FitBH { top, .. } => DestinationView::ContentWidth { top },
            ExplicitDestination::FitBV { left, .. } => DestinationView::ContentHeight { left },
        };
        Self {
            page: page.clone(),
            view,
        }
    }
}
