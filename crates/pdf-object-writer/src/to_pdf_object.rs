//! Conversion of values into PDF objects.

use pdf_graphics::{
    BlendMode, DashPattern, QuarterTurn, color::Color, point::Point, quad::Quad, rect::Rect,
    transform::Transform,
};
use pdf_object_reader::{
    object_id::ObjectId, object_variant::ObjectVariant, pdf_name::PdfName, pdf_string::PdfString,
    stream::StreamObject, string_kind::StringKind, text_string,
};

use crate::{
    error::{ObjectWriteError, ObjectWriteResult},
    object_ref::ObjectRef,
    object_store::ObjectStore,
};

/// A value that can be written as a PDF object: the counterpart of
/// [`FromPdfObject`](pdf_object_reader::FromPdfObject).
///
/// Values that PDF requires, or that are better stored, as indirect objects are added to
/// `objects` and referred to.
pub trait ToPdfObject {
    /// Encodes the value.
    ///
    /// # Errors
    /// Fails when the value has no PDF representation or a nested value fails.
    fn to_pdf_object(&self, objects: &mut ObjectStore) -> ObjectWriteResult<ObjectVariant>;
}

/// Human-readable text, written as PDFDocEncoding when it fits and UTF-16BE otherwise.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TextString<'a>(pub &'a str);

impl ToPdfObject for TextString<'_> {
    fn to_pdf_object(&self, _objects: &mut ObjectStore) -> ObjectWriteResult<ObjectVariant> {
        Ok(PdfString::from(
            text_string::encode(self.0),
            StringKind::Literal,
        ))
    }
}

/// Bytes in no particular encoding, such as a URI or the name of a destination.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ByteString<'a>(pub &'a [u8]);

impl ToPdfObject for ByteString<'_> {
    fn to_pdf_object(&self, _objects: &mut ObjectStore) -> ObjectWriteResult<ObjectVariant> {
        Ok(PdfString::from(self.0, StringKind::Literal))
    }
}

impl ToPdfObject for bool {
    fn to_pdf_object(&self, _objects: &mut ObjectStore) -> ObjectWriteResult<ObjectVariant> {
        Ok(ObjectVariant::Boolean(*self))
    }
}

impl ToPdfObject for i64 {
    fn to_pdf_object(&self, _objects: &mut ObjectStore) -> ObjectWriteResult<ObjectVariant> {
        Ok(ObjectVariant::Integer(*self))
    }
}

impl ToPdfObject for f64 {
    fn to_pdf_object(&self, _objects: &mut ObjectStore) -> ObjectWriteResult<ObjectVariant> {
        if !self.is_finite() {
            return Err(ObjectWriteError::NonFiniteNumber);
        }
        Ok(ObjectVariant::Real(*self))
    }
}

/// An absent value is null, which keeps the place of the ones after it in an array.
impl<T: ToPdfObject> ToPdfObject for Option<T> {
    fn to_pdf_object(&self, objects: &mut ObjectStore) -> ObjectWriteResult<ObjectVariant> {
        match self {
            Some(value) => value.to_pdf_object(objects),
            None => Ok(ObjectVariant::Null),
        }
    }
}

impl ToPdfObject for f32 {
    fn to_pdf_object(&self, _objects: &mut ObjectStore) -> ObjectWriteResult<ObjectVariant> {
        if !self.is_finite() {
            return Err(ObjectWriteError::NonFiniteNumber);
        }
        // Widening directly would keep the binary error, turning 0.1 into 0.10000000149.
        self.to_string()
            .parse()
            .map(ObjectVariant::Real)
            .map_err(|_| ObjectWriteError::NonFiniteNumber)
    }
}

impl ToPdfObject for PdfName {
    fn to_pdf_object(&self, _objects: &mut ObjectStore) -> ObjectWriteResult<ObjectVariant> {
        Ok(ObjectVariant::name_from_bytes(self.as_bytes()))
    }
}

impl ToPdfObject for StreamObject {
    fn to_pdf_object(&self, _objects: &mut ObjectStore) -> ObjectWriteResult<ObjectVariant> {
        Ok(ObjectVariant::Stream(self.clone()))
    }
}

impl<T: ToPdfObject + ?Sized> ToPdfObject for &T {
    fn to_pdf_object(&self, objects: &mut ObjectStore) -> ObjectWriteResult<ObjectVariant> {
        (**self).to_pdf_object(objects)
    }
}

/// A reference to the object.
impl ToPdfObject for ObjectId {
    fn to_pdf_object(&self, _objects: &mut ObjectStore) -> ObjectWriteResult<ObjectVariant> {
        Ok(ObjectVariant::Reference(*self))
    }
}

impl<T> ToPdfObject for ObjectRef<T> {
    fn to_pdf_object(&self, _objects: &mut ObjectStore) -> ObjectWriteResult<ObjectVariant> {
        Ok(ObjectVariant::Reference(self.id()))
    }
}

impl<T: ToPdfObject> ToPdfObject for [T] {
    fn to_pdf_object(&self, objects: &mut ObjectStore) -> ObjectWriteResult<ObjectVariant> {
        self.iter()
            .map(|value| value.to_pdf_object(objects))
            .collect::<ObjectWriteResult<_>>()
            .map(ObjectVariant::Array)
    }
}

/// The points as one array of alternating coordinates.
impl ToPdfObject for [Point] {
    fn to_pdf_object(&self, objects: &mut ObjectStore) -> ObjectWriteResult<ObjectVariant> {
        let coordinates: Vec<_> = self.iter().flat_map(|point| [point.x, point.y]).collect();
        coordinates.as_slice().to_pdf_object(objects)
    }
}

/// The quadrilaterals as one array of coordinates, as `/QuadPoints` gives them.
impl ToPdfObject for [Quad] {
    fn to_pdf_object(&self, objects: &mut ObjectStore) -> ObjectWriteResult<ObjectVariant> {
        let points: Vec<_> = self
            .iter()
            .flat_map(|quad| {
                // Viewers expect the bottom corners from left to right, like the top ones,
                // instead of the order along the perimeter.
                let [top_left, top_right, bottom_right, bottom_left] = quad.corners;
                [top_left, top_right, bottom_left, bottom_right]
            })
            .collect();
        points.as_slice().to_pdf_object(objects)
    }
}

/// The dash array alone, such as a border style's `/D`, which has no place for the phase.
impl ToPdfObject for DashPattern {
    fn to_pdf_object(&self, objects: &mut ObjectStore) -> ObjectWriteResult<ObjectVariant> {
        self.intervals.as_slice().to_pdf_object(objects)
    }
}

impl ToPdfObject for Rect {
    fn to_pdf_object(&self, objects: &mut ObjectStore) -> ObjectWriteResult<ObjectVariant> {
        let Self {
            left,
            top,
            right,
            bottom,
        } = self.normalized();
        [left, top, right, bottom].as_slice().to_pdf_object(objects)
    }
}

/// The red, green and blue components as an array, which is empty for a fully transparent
/// color, as for annotation colors. Other opacities are not part of it.
impl ToPdfObject for Color {
    fn to_pdf_object(&self, objects: &mut ObjectStore) -> ObjectWriteResult<ObjectVariant> {
        if *self == self.with_alpha(0.0) {
            return Ok(ObjectVariant::Array(Vec::new().into()));
        }
        [self.r, self.g, self.b].as_slice().to_pdf_object(objects)
    }
}

impl ToPdfObject for Transform {
    fn to_pdf_object(&self, objects: &mut ObjectStore) -> ObjectWriteResult<ObjectVariant> {
        self.to_row().as_slice().to_pdf_object(objects)
    }
}

/// The turn in degrees, as `/Rotate` gives it.
impl ToPdfObject for QuarterTurn {
    fn to_pdf_object(&self, objects: &mut ObjectStore) -> ObjectWriteResult<ObjectVariant> {
        i64::from(self.degrees()).to_pdf_object(objects)
    }
}

impl ToPdfObject for BlendMode {
    fn to_pdf_object(&self, _objects: &mut ObjectStore) -> ObjectWriteResult<ObjectVariant> {
        self.pdf_name()
            .map(|name| ObjectVariant::name_from_bytes(name.as_bytes()))
            .ok_or(ObjectWriteError::UnsupportedBlendMode(*self))
    }
}
