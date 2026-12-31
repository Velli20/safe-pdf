//! How the outline of a path is stroked.

use std::sync::Arc;

use crate::{DashPattern, LineCap, LineJoin, dash_pattern::DashPatternError};

/// The line parameters of the graphics state. Its default is the state PDF content starts
/// with.
#[derive(Debug, Clone, PartialEq)]
pub struct LineStyle {
    /// The line width in user space units.
    pub width: f32,
    /// The shape of the ends of open subpaths.
    pub cap: LineCap,
    /// The shape of corners.
    pub join: LineJoin,
    /// The ratio of miter length to line width above which corners are beveled.
    pub miter_limit: f32,
    /// The dashes, or `None` for a solid line.
    ///
    /// Shared so saving the graphics state does not copy the intervals.
    pub dash: Option<Arc<DashPattern>>,
}

impl Default for LineStyle {
    fn default() -> Self {
        Self {
            width: 1.0,
            cap: LineCap::Butt,
            join: LineJoin::Miter,
            miter_limit: 10.0,
            dash: None,
        }
    }
}

impl LineStyle {
    /// A solid line of `width` with round ends and corners.
    #[must_use]
    pub fn round(width: f32) -> Self {
        Self {
            width,
            cap: LineCap::Round,
            join: LineJoin::Round,
            ..Self::default()
        }
    }

    /// A line of `width` with dashes and gaps as long as `intervals`, which is solid without
    /// any.
    ///
    /// # Errors
    /// Fails when the intervals are not a valid dash pattern.
    pub fn dashed(width: f32, intervals: Vec<f32>) -> Result<Self, DashPatternError> {
        Ok(Self {
            width,
            dash: DashPattern::new(intervals, 0.0)?.map(Arc::new),
            ..Self::default()
        })
    }
}
