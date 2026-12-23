//! Semantic rules for annotation content: positive bounds, path vertex counts,
//! convex regions, and style ranges.
//!
//! Every range below excludes NaN and infinities, so no separate finiteness pass is
//! needed.
use std::ops::RangeBounds;

use crate::error::ValidationError;
use crate::kind::AnnotationKind;
use crate::models::{AnnotationContent, Quad};
use crate::pdf_data::{FreeTextDecoration, LinkInteraction, PathGeometry};
use crate::style::ResolvedStyle;
use crate::validate::Validate;
use pdf_graphics::color::Color;

/// A valid payload and style, and bounds that are stored or follow from the payload.
impl Validate for AnnotationContent {
    type Error = ValidationError;

    fn validate(&self) -> Result<(), ValidationError> {
        self.payload.validate()?;
        self.style.validate()?;
        self.bounds().map(drop)
    }
}

impl Validate for AnnotationKind {
    type Error = ValidationError;

    fn validate(&self) -> Result<(), ValidationError> {
        match self {
            Self::Highlight(v) | Self::Underline(v) | Self::Squiggly(v) | Self::StrikeOut(v) => {
                v.validate()
            }
            Self::Ink(strokes) => strokes.iter().try_for_each(|stroke| {
                if stroke.closed || stroke.points.len() < 2 {
                    return Err(ValidationError::InvalidInk);
                }
                stroke.validate()
            }),
            Self::FreeText(v) => v.validate(),
            Self::Link(v) => v.validate(),
            Self::Line(v) => v.check_path(false, 2..=2),
            Self::Polygon(v) => v.check_path(true, 3..),
            Self::PolyLine(v) => v.check_path(false, 2..),
            Self::Unknown { subtype } if subtype.is_empty() => {
                Err(ValidationError::InvalidMetadata {
                    field: "unknown subtype name",
                })
            }
            Self::TextNote(_)
            | Self::Widget(_)
            | Self::Square
            | Self::Circle
            | Self::Stamp(_)
            | Self::Caret(_)
            | Self::Popup { .. }
            | Self::Unknown { .. } => Ok(()),
        }
    }
}

/// A callout is open with two or three points.
impl Validate for FreeTextDecoration {
    type Error = ValidationError;

    fn validate(&self) -> Result<(), ValidationError> {
        if self
            .callout
            .as_ref()
            .is_some_and(|callout| callout.closed || !matches!(callout.points.len(), 2 | 3))
        {
            return Err(ValidationError::InvalidPath {
                field: "free-text callout",
            });
        }
        self.callout.validate()
    }
}

/// Link regions are optional, but present ones must be convex.
impl Validate for LinkInteraction {
    type Error = ValidationError;

    fn validate(&self) -> Result<(), ValidationError> {
        if self.quads.iter().flatten().all(Quad::is_convex) {
            Ok(())
        } else {
            Err(ValidationError::InvalidQuads)
        }
    }
}

impl PathGeometry {
    /// Vertices must have the given closure and a count within `count`.
    fn check_path(
        &self,
        closed: bool,
        count: impl RangeBounds<usize>,
    ) -> Result<(), ValidationError> {
        if self.vertices.closed != closed || !count.contains(&self.vertices.points.len()) {
            return Err(ValidationError::InvalidPath { field: "vertices" });
        }
        self.vertices.validate()
    }
}

/// Colors within zero through one, opacity within zero through one, finite
/// nonnegative border width and dash intervals, and a finite positive font size.
impl Validate for ResolvedStyle {
    type Error = ValidationError;

    fn validate(&self) -> Result<(), ValidationError> {
        if ![Some(self.color), self.background, self.border_color]
            .iter()
            .flatten()
            .all(Color::is_valid)
            || !(0.0..=1.0).contains(&self.opacity)
            || !(0.0..=f32::MAX).contains(&self.border_width)
            || !self
                .dash
                .iter()
                .flatten()
                .all(|v| (0.0..=f32::MAX).contains(v))
            || !(f32::MIN_POSITIVE..=f32::MAX).contains(&self.font_size)
        {
            return Err(ValidationError::InvalidStyle {
                field: "resolved style",
            });
        }
        Ok(())
    }
}
