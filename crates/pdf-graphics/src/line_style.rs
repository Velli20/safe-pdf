//! How the outline of a path is stroked.

use std::sync::Arc;

use crate::{DashPattern, LineCap, LineJoin};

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
