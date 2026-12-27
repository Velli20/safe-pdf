//! Gradients and tiling patterns.

use pdf_graphics::{Size, rect::Rect, transform::Transform};
use pdf_object_reader::object_variant::ObjectVariant;
use pdf_shading::{gradient_geometry::GradientGeometry, gradient_shading::Extend};

use crate::{
    color::ColorSpec,
    dictionary_encoder::DictionaryEncoder,
    drawn_content::DrawnContent,
    error::WriteError,
    linear_function::LinearFunction,
    object_store::ObjectStore,
    object_write_error::ObjectWriteResult,
    resource_builder::{Resource, ResourceCategory},
    to_pdf_object::ToPdfObject,
};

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
    /// Whether the first and last colors continue past the ends.
    pub extend: Extend,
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
    pub(crate) content: DrawnContent,
}

impl Resource for Gradient {
    const CATEGORY: ResourceCategory = ResourceCategory::Shading;
}

impl Resource for TilingPattern {
    const CATEGORY: ResourceCategory = ResourceCategory::Pattern;
}

impl ToPdfObject for Gradient {
    fn to_pdf_object(&self, objects: &mut ObjectStore) -> ObjectWriteResult<ObjectVariant> {
        let first = self
            .stops
            .first()
            .ok_or(WriteError::InvalidGradient("it has no stops"))?;
        let space = first
            .color
            .space()
            .ok_or(WriteError::InvalidGradient("a stop is a pattern"))?;
        for stop in &self.stops {
            if stop.color.space().as_ref() != Some(&space)
                || stop.color.components().len() != first.color.components().len()
            {
                return Err(
                    WriteError::InvalidGradient("its stops use different color spaces").into(),
                );
            }
        }
        let function = GradientFunction::new(&self.stops)?;

        let mut dictionary = DictionaryEncoder::new(objects);
        dictionary.object(b"ColorSpace", space);
        match self.geometry {
            GradientGeometry::Axial { start, end } => {
                dictionary.entry(b"ShadingType", &2)?;
                dictionary.entry(b"Coords", [start.x, start.y, end.x, end.y].as_slice())?;
            }
            GradientGeometry::Radial {
                start,
                start_radius,
                end,
                end_radius,
            } => {
                dictionary.entry(b"ShadingType", &3)?;
                let circles = [start.x, start.y, start_radius, end.x, end.y, end_radius];
                dictionary.entry(b"Coords", circles.as_slice())?;
            }
        }
        dictionary.entry(b"Extend", [self.extend.start, self.extend.end].as_slice())?;
        dictionary.entry(b"Function", &function)?;
        Ok(dictionary.finish())
    }
}

/// The color of a gradient by position, from 0 to 1.
struct GradientFunction<'a> {
    /// The transitions that together cover the whole range; at least one.
    segments: Vec<LinearFunction<'a>>,
    /// Where each segment but the first starts.
    bounds: Vec<f32>,
}

impl<'a> GradientFunction<'a> {
    /// Connects `stops`, continuing the first and last colors to the ends of the range.
    /// Stops at the same offset leave no room for a transition, which makes a hard edge.
    fn new(stops: &'a [GradientStop]) -> ObjectWriteResult<Self> {
        let mut function = Self {
            segments: Vec::new(),
            bounds: Vec::new(),
        };
        let mut offset = 0.0;
        let mut color = stops
            .first()
            .map_or(&[][..], |stop| stop.color.components());
        for stop in stops {
            if !(offset..=1.0).contains(&stop.offset) {
                return Err(
                    WriteError::InvalidGradient("its offsets do not increase from 0 to 1").into(),
                );
            }
            let end = stop.color.components();
            if stop.offset > offset {
                function.push(offset, LinearFunction { start: color, end });
            }
            offset = stop.offset;
            color = end;
        }
        if offset < 1.0 {
            let start = color;
            function.push(offset, LinearFunction { start, end: color });
        }
        Ok(function)
    }

    /// Appends a transition starting at `offset`.
    fn push(&mut self, offset: f32, segment: LinearFunction<'a>) {
        if !self.segments.is_empty() {
            self.bounds.push(offset);
        }
        self.segments.push(segment);
    }
}

impl ToPdfObject for GradientFunction<'_> {
    fn to_pdf_object(&self, objects: &mut ObjectStore) -> ObjectWriteResult<ObjectVariant> {
        if let [segment] = self.segments.as_slice() {
            return segment.to_pdf_object(objects);
        }
        let mut dictionary = DictionaryEncoder::new(objects);
        dictionary.entry(b"FunctionType", &3)?;
        dictionary.entry(b"Domain", [0, 1].as_slice())?;
        dictionary.entry(b"Functions", self.segments.as_slice())?;
        dictionary.entry(b"Bounds", self.bounds.as_slice())?;
        dictionary.entry(b"Encode", [0, 1].repeat(self.segments.len()).as_slice())?;
        Ok(dictionary.finish())
    }
}

impl ToPdfObject for TilingPattern {
    fn to_pdf_object(&self, objects: &mut ObjectStore) -> ObjectWriteResult<ObjectVariant> {
        let mut dictionary = DictionaryEncoder::new(objects);
        dictionary.name(b"Type", b"Pattern");
        dictionary.entry(b"PatternType", &1)?;
        dictionary.entry(b"PaintType", &1)?;
        dictionary.entry(b"TilingType", &1)?;
        dictionary.entry(b"BBox", &self.cell)?;
        dictionary.entry(b"XStep", &self.step.width)?;
        dictionary.entry(b"YStep", &self.step.height)?;
        dictionary.entry(b"Matrix", &self.matrix)?;
        self.content.to_stream(dictionary)
    }
}
