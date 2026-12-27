//! Colors, borders and geometry as annotation dictionaries hold them.

use pdf_annotation_core::{
    models::{Point, Quad},
    pdf_data::{
        BorderEffect, BorderEffectStyle, CaretSymbolStyle, LineEndingStyle, LinkHighlightMode,
    },
    style::{Alignment, ResolvedStyle},
};
use pdf_graphics::{color::Color, rect::Rect};
use pdf_object_reader::object_variant::ObjectVariant;

use crate::{
    dictionary_encoder::DictionaryEncoder, object_store::ObjectStore,
    object_write_error::ObjectWriteResult, to_pdf_object::ToPdfObject,
};

/// A color as an array of components, which is empty for a transparent one. Other opacities
/// are not part of it.
pub(crate) struct AnnotationColor(pub(crate) Color);

impl ToPdfObject for AnnotationColor {
    fn to_pdf_object(&self, objects: &mut ObjectStore) -> ObjectWriteResult<ObjectVariant> {
        let Self(color) = self;
        if *color == color.with_alpha(0.0) {
            return Ok(ObjectVariant::Array(Vec::new().into()));
        }
        [color.r, color.g, color.b]
            .as_slice()
            .to_pdf_object(objects)
    }
}

/// The border of a style as a `/BS` dictionary.
pub(crate) struct BorderStyleDictionary<'a>(pub(crate) &'a ResolvedStyle);

impl ToPdfObject for BorderStyleDictionary<'_> {
    fn to_pdf_object(&self, objects: &mut ObjectStore) -> ObjectWriteResult<ObjectVariant> {
        let Self(style) = self;
        let mut dictionary = DictionaryEncoder::new(objects);
        dictionary.entry(b"W", &style.border_width)?;
        match style.dash.as_deref() {
            Some(dash) if !dash.is_empty() => {
                dictionary.name(b"S", b"D");
                dictionary.entry(b"D", dash)?;
            }
            _ => dictionary.name(b"S", b"S"),
        }
        Ok(dictionary.finish())
    }
}

/// The border of a style as a `/Border` array, for annotations without a `/BS`.
pub(crate) struct BorderArray<'a>(pub(crate) &'a ResolvedStyle);

impl ToPdfObject for BorderArray<'_> {
    fn to_pdf_object(&self, objects: &mut ObjectStore) -> ObjectWriteResult<ObjectVariant> {
        let Self(style) = self;
        // Square corners.
        let mut array = vec![ObjectVariant::Integer(0), ObjectVariant::Integer(0)];
        array.push(style.border_width.to_pdf_object(objects)?);
        if let Some(dash) = style.dash.as_deref().filter(|dash| !dash.is_empty()) {
            array.push(dash.to_pdf_object(objects)?);
        }
        Ok(ObjectVariant::Array(array.into()))
    }
}

/// The distances between the edges of two rectangles: left, top, right and bottom.
pub(crate) struct EdgeInsets(pub(crate) Rect);

impl ToPdfObject for EdgeInsets {
    fn to_pdf_object(&self, objects: &mut ObjectStore) -> ObjectWriteResult<ObjectVariant> {
        let Self(insets) = self;
        [insets.left, insets.top, insets.right, insets.bottom]
            .as_slice()
            .to_pdf_object(objects)
    }
}

/// Points as one array of alternating coordinates.
pub(crate) struct PointList<'a>(pub(crate) &'a [Point]);

impl ToPdfObject for PointList<'_> {
    fn to_pdf_object(&self, objects: &mut ObjectStore) -> ObjectWriteResult<ObjectVariant> {
        let coordinates: Vec<_> = self.0.iter().flat_map(|point| [point.x, point.y]).collect();
        coordinates.as_slice().to_pdf_object(objects)
    }
}

/// Quadrilaterals as one array of coordinates.
pub(crate) struct QuadPoints<'a>(pub(crate) &'a [Quad]);

impl ToPdfObject for QuadPoints<'_> {
    fn to_pdf_object(&self, objects: &mut ObjectStore) -> ObjectWriteResult<ObjectVariant> {
        let points: Vec<_> = self
            .0
            .iter()
            .flat_map(|quad| {
                // Viewers expect the bottom corners from left to right, like the top ones,
                // instead of the order along the perimeter.
                let [top_left, top_right, bottom_right, bottom_left] = quad.corners;
                [top_left, top_right, bottom_left, bottom_right]
            })
            .collect();
        PointList(&points).to_pdf_object(objects)
    }
}

impl ToPdfObject for Alignment {
    fn to_pdf_object(&self, _objects: &mut ObjectStore) -> ObjectWriteResult<ObjectVariant> {
        Ok(ObjectVariant::Integer(match self {
            Self::Left => 0,
            Self::Center => 1,
            Self::Right => 2,
        }))
    }
}

impl ToPdfObject for LineEndingStyle {
    fn to_pdf_object(&self, _objects: &mut ObjectStore) -> ObjectWriteResult<ObjectVariant> {
        Ok(ObjectVariant::name_from_bytes(match self {
            Self::Butt => b"Butt",
            Self::Circle => b"Circle",
            Self::Diamond => b"Diamond",
            Self::OpenArrow => b"OpenArrow",
            Self::ClosedArrow => b"ClosedArrow",
            Self::None => b"None",
            Self::Square => b"Square",
            Self::Slash => b"Slash",
            Self::Unknown(name) => name,
        }))
    }
}

impl ToPdfObject for CaretSymbolStyle {
    fn to_pdf_object(&self, _objects: &mut ObjectStore) -> ObjectWriteResult<ObjectVariant> {
        Ok(ObjectVariant::name_from_bytes(match self {
            Self::P => b"P",
            Self::None => b"None",
            Self::Unknown(name) => name,
        }))
    }
}

impl ToPdfObject for LinkHighlightMode {
    fn to_pdf_object(&self, _objects: &mut ObjectStore) -> ObjectWriteResult<ObjectVariant> {
        Ok(ObjectVariant::name_from_bytes(match self {
            Self::Invert => b"I",
            Self::Outline => b"O",
            Self::Push => b"P",
            Self::None => b"N",
            Self::Toggle => b"T",
            Self::Unknown(name) => name,
        }))
    }
}

impl ToPdfObject for BorderEffectStyle {
    fn to_pdf_object(&self, _objects: &mut ObjectStore) -> ObjectWriteResult<ObjectVariant> {
        Ok(ObjectVariant::name_from_bytes(match self {
            Self::None => b"S",
            Self::Cloudy => b"C",
            Self::Unknown(name) => name,
        }))
    }
}

impl ToPdfObject for BorderEffect {
    fn to_pdf_object(&self, objects: &mut ObjectStore) -> ObjectWriteResult<ObjectVariant> {
        let mut dictionary = DictionaryEncoder::new(objects);
        dictionary.optional(b"S", self.style.as_ref())?;
        dictionary.optional(b"I", self.intensity.as_ref())?;
        Ok(dictionary.finish())
    }
}
