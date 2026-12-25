//! Subtype-specific payload decoding for the `/Subtype` vocabulary Core retains.
use crate::error::{DecodeResult, SourceDecodeError};
use crate::models::{Point, Quad};
use crate::pdf_data::{
    CaretAnnotation, CaretSymbolStyle, FreeTextAnnotation, FreeTextDecoration, InkAnnotation,
    InkList, LineAnnotation, LineEndingStyle, LinkAnnotation, LinkHighlightMode, LinkInteraction,
    NativeAnnotation, PathGeometry, PolyPathAnnotation, PopupAnnotation, SquareCircleAnnotation,
    StampAnnotation, TextAnnotation, TextMarkupAnnotation,
};
use pdf_graphics::polyline::Polyline;
use pdf_object_reader::{FromPdfObject, ObjectAccess, ObjectContext, ReadResult};
use pdf_object_reader::{object_id::ObjectId, pdf_name::PdfName};

/// Dispatches on `/Subtype`; unrecognized names retain their bytes unparsed.
impl FromPdfObject for NativeAnnotation {
    fn from_pdf_object(
        mut context: ObjectContext<'_, impl ObjectAccess + ?Sized>,
    ) -> ReadResult<Self> {
        let subtype = context.entries()?.required::<PdfName>(b"Subtype")?;
        Ok(match subtype.as_ref() {
            b"Text" => Self::Text(Box::new(context.decode()?)),
            b"Link" => Self::Link(Box::new(context.decode()?)),
            b"FreeText" => Self::FreeText(Box::new(context.decode()?)),
            b"Line" => Self::Line(Box::new(context.decode()?)),
            b"Square" => Self::Square(Box::new(context.decode()?)),
            b"Circle" => Self::Circle(Box::new(context.decode()?)),
            b"Polygon" => Self::Polygon(Box::new(context.decode()?)),
            b"PolyLine" => Self::PolyLine(Box::new(context.decode()?)),
            b"Highlight" => Self::Highlight(Box::new(context.decode()?)),
            b"Underline" => Self::Underline(Box::new(context.decode()?)),
            b"Squiggly" => Self::Squiggly(Box::new(context.decode()?)),
            b"StrikeOut" => Self::StrikeOut(Box::new(context.decode()?)),
            b"Stamp" => Self::Stamp(Box::new(context.decode()?)),
            b"Caret" => Self::Caret(Box::new(context.decode()?)),
            b"Ink" => Self::Ink(Box::new(context.decode()?)),
            b"Popup" => Self::Popup(Box::new(context.decode()?)),
            b"Widget" => Self::Widget(Box::new(context.decode()?)),
            _ => Self::Unknown {
                subtype: subtype.to_vec(),
            },
        })
    }
}

impl FromPdfObject for TextAnnotation {
    fn from_pdf_object(context: ObjectContext<'_, impl ObjectAccess + ?Sized>) -> ReadResult<Self> {
        let mut dictionary = context.dictionary()?;
        Ok(Self {
            open: dictionary.optional(b"Open")?,
            name: dictionary.optional(b"Name")?,
            state: dictionary.optional(b"State")?,
            state_model: dictionary.optional(b"StateModel")?,
            intent: dictionary.optional(b"IT")?,
        })
    }
}

/// Reads a link's `/QuadPoints`, `/H`, `/Dest` and `/A`.
impl FromPdfObject for LinkInteraction {
    fn from_pdf_object(context: ObjectContext<'_, impl ObjectAccess + ?Sized>) -> ReadResult<Self> {
        let mut dictionary = context.dictionary()?;
        Ok(Self {
            quads: dictionary
                .optional(b"QuadPoints")?
                .map(quad_points)
                .transpose()?,
            highlight_mode: dictionary.optional(b"H")?,
            destination: dictionary.optional(b"Dest")?,
            action: dictionary.optional(b"A")?,
        })
    }
}

impl FromPdfObject for LinkAnnotation {
    fn from_pdf_object(
        mut context: ObjectContext<'_, impl ObjectAccess + ?Sized>,
    ) -> ReadResult<Self> {
        let interaction = context.reborrow().decode()?;
        let mut dictionary = context.dictionary()?;
        Ok(Self {
            interaction,
            border_style: dictionary.optional(b"BS")?,
            border_effect: dictionary.optional(b"BE")?,
        })
    }
}

/// Reads a free text's `/RC`, `/CL` and `/BE`.
impl FromPdfObject for FreeTextDecoration {
    fn from_pdf_object(context: ObjectContext<'_, impl ObjectAccess + ?Sized>) -> ReadResult<Self> {
        let mut dictionary = context.dictionary()?;
        Ok(Self {
            rich_contents: dictionary.optional(b"RC")?,
            callout: dictionary.optional(b"CL")?.map(callout_line).transpose()?,
            border_effect: dictionary.optional(b"BE")?,
        })
    }
}

impl FromPdfObject for FreeTextAnnotation {
    fn from_pdf_object(
        mut context: ObjectContext<'_, impl ObjectAccess + ?Sized>,
    ) -> ReadResult<Self> {
        let decoration = context.reborrow().decode()?;
        let mut dictionary = context.dictionary()?;
        Ok(Self {
            decoration,
            default_appearance: dictionary.optional(b"DA")?,
            quadding: dictionary.optional(b"Q")?,
            default_style: dictionary.optional(b"DS")?,
            difference_rect: dictionary.lenient(b"RD"),
            intent: dictionary.optional(b"IT")?,
        })
    }
}

/// Reads a line's `/L` endpoints, or a polygon's or polyline's `/Vertices`, with the `/LE`
/// endings; only the `Polygon` subtype closes its path.
impl FromPdfObject for PathGeometry {
    fn from_pdf_object(context: ObjectContext<'_, impl ObjectAccess + ?Sized>) -> ReadResult<Self> {
        let mut dictionary = context.dictionary()?;
        let subtype = dictionary.required::<PdfName>(b"Subtype")?;
        let points = match subtype.as_bytes() {
            b"Line" => point_list(b"L", dictionary.required::<[f32; 4]>(b"L")?.to_vec())?,
            _ => point_list(b"Vertices", dictionary.required(b"Vertices")?)?,
        };
        Ok(Self {
            vertices: Polyline::new(points, subtype.as_bytes() == b"Polygon"),
            endings: dictionary.optional(b"LE")?,
        })
    }
}

impl FromPdfObject for LineAnnotation {
    fn from_pdf_object(
        mut context: ObjectContext<'_, impl ObjectAccess + ?Sized>,
    ) -> ReadResult<Self> {
        let path = context.reborrow().decode()?;
        let mut dictionary = context.dictionary()?;
        Ok(Self {
            path,
            border_style: dictionary.optional(b"BS")?,
            interior_color: dictionary.optional(b"IC")?,
            leader_line_length: dictionary.optional(b"LL")?,
            leader_line_extension: dictionary.optional(b"LLE")?,
            caption: dictionary.optional(b"Cap")?,
            intent: dictionary.optional(b"IT")?,
        })
    }
}

impl FromPdfObject for SquareCircleAnnotation {
    fn from_pdf_object(context: ObjectContext<'_, impl ObjectAccess + ?Sized>) -> ReadResult<Self> {
        let mut dictionary = context.dictionary()?;
        Ok(Self {
            border_style: dictionary.optional(b"BS")?,
            interior_color: dictionary.optional(b"IC")?,
            border_effect: dictionary.optional(b"BE")?,
            difference_rect: dictionary.lenient(b"RD"),
        })
    }
}

impl FromPdfObject for PolyPathAnnotation {
    fn from_pdf_object(
        mut context: ObjectContext<'_, impl ObjectAccess + ?Sized>,
    ) -> ReadResult<Self> {
        let path = context.reborrow().decode()?;
        let mut dictionary = context.dictionary()?;
        Ok(Self {
            path,
            interior_color: dictionary.optional(b"IC")?,
            border_style: dictionary.optional(b"BS")?,
            intent: dictionary.optional(b"IT")?,
        })
    }
}

impl FromPdfObject for TextMarkupAnnotation {
    fn from_pdf_object(context: ObjectContext<'_, impl ObjectAccess + ?Sized>) -> ReadResult<Self> {
        Ok(Self {
            quad_points: quad_points(context.dictionary()?.required(b"QuadPoints")?)?,
        })
    }
}

impl FromPdfObject for StampAnnotation {
    fn from_pdf_object(context: ObjectContext<'_, impl ObjectAccess + ?Sized>) -> ReadResult<Self> {
        Ok(Self {
            name: context.dictionary()?.optional(b"Name")?,
        })
    }
}

impl FromPdfObject for CaretAnnotation {
    fn from_pdf_object(context: ObjectContext<'_, impl ObjectAccess + ?Sized>) -> ReadResult<Self> {
        let mut dictionary = context.dictionary()?;
        Ok(Self {
            difference_rect: dictionary.lenient(b"RD"),
            style: dictionary.optional(b"Sy")?,
        })
    }
}

impl FromPdfObject for InkAnnotation {
    fn from_pdf_object(context: ObjectContext<'_, impl ObjectAccess + ?Sized>) -> ReadResult<Self> {
        let mut dictionary = context.dictionary()?;
        Ok(Self {
            // Producers omit `/InkList` when the strokes live only in the appearance stream,
            // which still draws the annotation, so a missing entry reads as no strokes.
            ink_list: dictionary.optional(b"InkList")?.unwrap_or_default(),
            border_style: dictionary.optional(b"BS")?,
            interior_color: dictionary.optional(b"IC")?,
        })
    }
}

/// Reads `/InkList`, an array of flat `[x1 y1 x2 y2 ...]` stroke arrays.
impl FromPdfObject for InkList {
    fn from_pdf_object(context: ObjectContext<'_, impl ObjectAccess + ?Sized>) -> ReadResult<Self> {
        let strokes: Vec<Vec<f32>> = context.array()?.read_all()?;
        Ok(Self {
            strokes: strokes
                .into_iter()
                .map(|stroke| {
                    Ok(Polyline {
                        points: point_list(b"InkList", stroke)?,
                        closed: false,
                    })
                })
                .collect::<DecodeResult<_>>()?,
        })
    }
}

impl FromPdfObject for PopupAnnotation {
    fn from_pdf_object(context: ObjectContext<'_, impl ObjectAccess + ?Sized>) -> ReadResult<Self> {
        let mut dictionary = context.dictionary()?;
        Ok(Self {
            // The parent is identified by its object number and never resolved.
            parent: dictionary.reference(b"Parent").map(ObjectId::number),
            open: dictionary.optional(b"Open")?,
        })
    }
}

/// Reads a `/Sy` caret symbol name, preserving unknown names.
impl FromPdfObject for CaretSymbolStyle {
    fn from_pdf_object(context: ObjectContext<'_, impl ObjectAccess + ?Sized>) -> ReadResult<Self> {
        let name = context.decode::<PdfName>()?;
        Ok(match &*name {
            b"P" => Self::P,
            b"None" => Self::None,
            other => Self::Unknown(Vec::from(other)),
        })
    }
}

/// Reads a link's `/H` highlight mode name, preserving unknown names.
impl FromPdfObject for LinkHighlightMode {
    fn from_pdf_object(context: ObjectContext<'_, impl ObjectAccess + ?Sized>) -> ReadResult<Self> {
        let name = context.decode::<PdfName>()?;
        Ok(match &*name {
            b"I" => Self::Invert,
            b"O" => Self::Outline,
            b"P" => Self::Push,
            b"N" => Self::None,
            b"T" => Self::Toggle,
            other => Self::Unknown(Vec::from(other)),
        })
    }
}

/// Reads one `/LE` line ending name, preserving unknown names.
impl FromPdfObject for LineEndingStyle {
    fn from_pdf_object(context: ObjectContext<'_, impl ObjectAccess + ?Sized>) -> ReadResult<Self> {
        let name = context.decode::<PdfName>()?;
        Ok(match &*name {
            b"S" | b"Slash" => Self::Slash,
            b"B" | b"Square" => Self::Square,
            b"C" | b"Circle" => Self::Circle,
            b"D" | b"Diamond" => Self::Diamond,
            b"OpenArrow" => Self::OpenArrow,
            b"ClosedArrow" => Self::ClosedArrow,
            b"Butt" => Self::Butt,
            b"None" => Self::None,
            other => Self::Unknown(Vec::from(other)),
        })
    }
}

/// Pairs a flat `[x1 y1 x2 y2 ...]` coordinate list into points.
fn point_list(key: &'static [u8], values: Vec<f32>) -> DecodeResult<Vec<Point>> {
    if !values.len().is_multiple_of(2) {
        return Err(SourceDecodeError::InvalidEntry {
            entry: key,
            reason: format!("expected an even number of values, found {}", values.len()),
        });
    }
    Ok(values
        .as_chunks::<2>()
        .0
        .iter()
        .map(|&[x, y]| Point { x, y })
        .collect())
}

/// Parses a free-text callout's required two or three vertices.
fn callout_line(values: Vec<f32>) -> DecodeResult<Polyline> {
    let points = point_list(b"CL", values)?;
    if !matches!(points.len(), 2 | 3) {
        return Err(SourceDecodeError::InvalidEntry {
            entry: b"CL",
            reason: format!("expected two or three points, found {}", points.len()),
        });
    }
    Ok(Polyline {
        points,
        closed: false,
    })
}

/// Groups a flat `/QuadPoints` list into quadrilaterals of eight coordinates each.
fn quad_points(values: Vec<f32>) -> DecodeResult<Vec<Quad>> {
    if !values.len().is_multiple_of(8) {
        return Err(SourceDecodeError::InvalidEntry {
            entry: b"QuadPoints",
            reason: format!("expected a multiple of 8 numbers, found {}", values.len()),
        });
    }
    Ok(values
        .as_chunks::<8>()
        .0
        .iter()
        // Convert the PDF's top-left, top-right, bottom-left, bottom-right
        // points into perimeter order.
        .map(|&[x1, y1, x2, y2, x3, y3, x4, y4]| Quad {
            corners: [
                Point { x: x1, y: y1 },
                Point { x: x2, y: y2 },
                Point { x: x4, y: y4 },
                Point { x: x3, y: y3 },
            ],
        })
        .collect())
}
