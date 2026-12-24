//! Gradients and tiling patterns.

use pdf_graphics::{Size, point::Point, rect::Rect, transform::Transform};
use pdf_object_reader::object_variant::ObjectVariant;

use crate::{
    color::ColorSpec,
    content_builder::ContentBuilder,
    encode::ToPdfObject,
    error::WriteResult,
    object_store::ObjectStore,
    resource_builder::{Resource, ResourceBuilder, ResourceCategory},
};

/// The line or circles a gradient runs along.
#[derive(Debug, Clone, PartialEq)]
pub enum GradientGeometry {
    /// Along the line between two points.
    Axial {
        /// Where the gradient starts.
        start: Point,
        /// Where the gradient ends.
        end: Point,
    },
    /// Between two circles.
    Radial {
        /// The center of the starting circle.
        start: Point,
        /// The radius of the starting circle.
        start_radius: f32,
        /// The center of the ending circle.
        end: Point,
        /// The radius of the ending circle.
        end_radius: f32,
    },
}

/// The color at one position of a gradient.
#[derive(Debug, Clone, PartialEq)]
pub struct GradientStop {
    /// The position, from 0 at the start to 1 at the end.
    pub offset: f32,
    /// The color. All stops of a gradient use the same color space.
    pub color: ColorSpec,
}

/// A smooth transition between colors, written as a shading.
#[derive(Debug, Clone, PartialEq)]
pub struct Gradient {
    /// The line or circles it runs along.
    pub geometry: GradientGeometry,
    /// The colors, in increasing offset order.
    pub stops: Vec<GradientStop>,
    /// Whether the first color continues before the start.
    pub extend_start: bool,
    /// Whether the last color continues past the end.
    pub extend_end: bool,
}

/// Content repeated at regular intervals.
#[derive(Debug)]
pub struct TilingPattern {
    /// The bounds of one tile.
    pub(crate) cell: Rect,
    /// The distance between tiles.
    pub(crate) step: Size,
    /// The mapping from pattern space to the page's initial coordinates.
    pub(crate) matrix: Transform,
    /// What a tile draws.
    pub(crate) content: ContentBuilder,
    /// What the content uses.
    pub(crate) resources: ResourceBuilder,
}

impl Resource for Gradient {
    const CATEGORY: ResourceCategory = ResourceCategory::Shading;
}

impl Resource for TilingPattern {
    const CATEGORY: ResourceCategory = ResourceCategory::Pattern;
}

impl ToPdfObject for Gradient {
    fn to_pdf_object(&self, objects: &mut ObjectStore) -> WriteResult<ObjectVariant> {
        todo!("write a type 2 or 3 shading with a stitched function")
    }
}

impl ToPdfObject for TilingPattern {
    fn to_pdf_object(&self, objects: &mut ObjectStore) -> WriteResult<ObjectVariant> {
        todo!("write a colored tiling pattern stream")
    }
}
