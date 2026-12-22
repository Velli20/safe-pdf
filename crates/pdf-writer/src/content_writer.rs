//! PDF content stream operator serializer and ergonomic [`ContentBuilder`].

use std::collections::BTreeSet;
use std::io::Write;

use pdf_content_stream_operators::{
    PdfTextItem, color_operators::ColorOperands, variants::PdfOperatorVariant,
};
use pdf_font::encode_win_ansi;
use pdf_graphics::{LineCap, LineJoin, TextRenderingMode, transform::Transform};
use pdf_object_reader::inline_bytes::InlineBytes;

use crate::counting_writer::CountingWriter;
use crate::document_builder::{FontId, ImageId};
use crate::error::WriteError;
use crate::object_serializer::{write_integer, write_literal_string, write_name, write_real};

/// Serializes a single [`PdfOperatorVariant`] into PDF content-stream syntax.
///
/// Reuses canonical PDF syntax rules from [`crate::object_serializer`] for fixed-point
/// real numbers, `#XX`-escaped names, and literal strings. Does not append a trailing
/// newline.
pub fn write_operator<W: Write>(writer: &mut W, op: &PdfOperatorVariant) -> Result<(), WriteError> {
    let mut counting = CountingWriter::new(writer);
    write_operator_inner(&mut counting, op)
}

/// Serializes a slice of [`PdfOperatorVariant`] values into a PDF content stream,
/// terminating each operator with `\n`.
pub fn write_operators<W: Write>(
    writer: &mut W,
    ops: &[PdfOperatorVariant],
) -> Result<(), WriteError> {
    let mut counting = CountingWriter::new(writer);
    for op in ops {
        write_operator_inner(&mut counting, op)?;
        counting.write_byte(b'\n')?;
    }
    Ok(())
}

fn write_operator_inner<W: Write>(
    writer: &mut CountingWriter<W>,
    op: &PdfOperatorVariant,
) -> Result<(), WriteError> {
    match op {
        PdfOperatorVariant::LineTo { x, y } => write_reals_and_op(writer, &[*x, *y], b"l"),
        PdfOperatorVariant::MoveTo { x, y } => write_reals_and_op(writer, &[*x, *y], b"m"),
        PdfOperatorVariant::CurveTo {
            x1,
            y1,
            x2,
            y2,
            x3,
            y3,
        } => write_reals_and_op(writer, &[*x1, *y1, *x2, *y2, *x3, *y3], b"c"),
        PdfOperatorVariant::CurveToV { x2, y2, x3, y3 } => {
            write_reals_and_op(writer, &[*x2, *y2, *x3, *y3], b"v")
        }
        PdfOperatorVariant::CurveToY { x1, y1, x3, y3 } => {
            write_reals_and_op(writer, &[*x1, *y1, *x3, *y3], b"y")
        }
        PdfOperatorVariant::ClosePath => writer.write_bytes(b"h"),
        PdfOperatorVariant::Rectangle {
            x,
            y,
            width,
            height,
        } => write_reals_and_op(writer, &[*x, *y, *width, *height], b"re"),
        PdfOperatorVariant::StrokePath => writer.write_bytes(b"S"),
        PdfOperatorVariant::CloseStrokePath => writer.write_bytes(b"s"),
        PdfOperatorVariant::FillPathNonZero => writer.write_bytes(b"f"),
        PdfOperatorVariant::FillPathEvenOdd => writer.write_bytes(b"f*"),
        PdfOperatorVariant::FillAndStrokePathNonZero => writer.write_bytes(b"B"),
        PdfOperatorVariant::FillAndStrokePathEvenOdd => writer.write_bytes(b"B*"),
        PdfOperatorVariant::CloseFillAndStrokePathNonZero => writer.write_bytes(b"b"),
        PdfOperatorVariant::CloseFillAndStrokePathEvenOdd => writer.write_bytes(b"b*"),
        PdfOperatorVariant::EndPath => writer.write_bytes(b"n"),
        PdfOperatorVariant::ClipNonZero => writer.write_bytes(b"W"),
        PdfOperatorVariant::ClipEvenOdd => writer.write_bytes(b"W*"),
        PdfOperatorVariant::SetGrayFill { gray } => write_reals_and_op(writer, &[*gray], b"g"),
        PdfOperatorVariant::SetGrayStroke { gray } => write_reals_and_op(writer, &[*gray], b"G"),
        PdfOperatorVariant::SetRGBFill { r, g, b } => {
            write_reals_and_op(writer, &[*r, *g, *b], b"rg")
        }
        PdfOperatorVariant::SetRGBStroke { r, g, b } => {
            write_reals_and_op(writer, &[*r, *g, *b], b"RG")
        }
        PdfOperatorVariant::SetCMYKFill { c, m, y, k } => {
            write_reals_and_op(writer, &[*c, *m, *y, *k], b"k")
        }
        PdfOperatorVariant::SetCMYKStroke { c, m, y, k } => {
            write_reals_and_op(writer, &[*c, *m, *y, *k], b"K")
        }
        PdfOperatorVariant::SetLineWidth { width } => write_reals_and_op(writer, &[*width], b"w"),
        PdfOperatorVariant::SetLineCapStyle { style } => {
            write_integer(writer, i64::from(style.as_pdf_code()))?;
            writer.write_bytes(b" J")
        }
        PdfOperatorVariant::SetLineJoinStyle { style } => {
            write_integer(writer, i64::from(style.as_pdf_code()))?;
            writer.write_bytes(b" j")
        }
        PdfOperatorVariant::SetMiterLimit { limit } => write_reals_and_op(writer, &[*limit], b"M"),
        PdfOperatorVariant::SetDashPattern { array, phase } => {
            writer.write_byte(b'[')?;
            for (index, &value) in array.iter().enumerate() {
                if index > 0 {
                    writer.write_byte(b' ')?;
                }
                write_real(writer, f64::from(value))?;
            }
            writer.write_bytes(b"] ")?;
            write_real(writer, f64::from(*phase))?;
            writer.write_bytes(b" d")
        }
        PdfOperatorVariant::SetFlatnessTolerance { tolerance } => {
            write_reals_and_op(writer, &[*tolerance], b"i")
        }
        PdfOperatorVariant::SetGraphicsStateFromDict { dict_name } => {
            write_name(writer, dict_name.as_bytes())?;
            writer.write_bytes(b" gs")
        }
        PdfOperatorVariant::SaveGraphicsState => writer.write_bytes(b"q"),
        PdfOperatorVariant::RestoreGraphicsState => writer.write_bytes(b"Q"),
        PdfOperatorVariant::ConcatMatrix { matrix } => {
            write_reals_and_op(writer, &matrix.to_row(), b"cm")
        }
        PdfOperatorVariant::BeginMarkedContent { tag } => {
            write_name(writer, tag.as_bytes())?;
            writer.write_bytes(b" BMC")
        }
        PdfOperatorVariant::BeginMarkedContentWithProps(props) => {
            write_name(writer, props.tag())?;
            writer.write_byte(b' ')?;
            if let Some(prop_name) = props.properties() {
                write_name(writer, prop_name)?;
            } else {
                writer.write_bytes(b"<<>>")?;
            }
            writer.write_bytes(b" BDC")
        }
        PdfOperatorVariant::EndMarkedContent => writer.write_bytes(b"EMC"),
        PdfOperatorVariant::BeginText => writer.write_bytes(b"BT"),
        PdfOperatorVariant::EndText => writer.write_bytes(b"ET"),
        PdfOperatorVariant::MoveTextPosition { tx, ty } => {
            write_reals_and_op(writer, &[*tx, *ty], b"Td")
        }
        PdfOperatorVariant::MoveTextPositionAndSetLeading { tx, ty } => {
            write_reals_and_op(writer, &[*tx, *ty], b"TD")
        }
        PdfOperatorVariant::SetTextMatrix { matrix } => {
            write_reals_and_op(writer, &matrix.to_row(), b"Tm")
        }
        PdfOperatorVariant::MoveToNextLine => writer.write_bytes(b"T*"),
        PdfOperatorVariant::ShowText { text } => {
            let bytes = expect_text_bytes(text, "Tj")?;
            write_literal_string(writer, bytes)?;
            writer.write_bytes(b" Tj")
        }
        PdfOperatorVariant::MoveNextLineShowText { text } => {
            let bytes = expect_text_bytes(text, "'")?;
            write_literal_string(writer, bytes)?;
            writer.write_bytes(b" '")
        }
        PdfOperatorVariant::SetSpacingMoveShowText {
            word_spacing,
            char_spacing,
            text,
        } => {
            let bytes = expect_text_bytes(text, "\"")?;
            write_real(writer, f64::from(*word_spacing))?;
            writer.write_byte(b' ')?;
            write_real(writer, f64::from(*char_spacing))?;
            writer.write_byte(b' ')?;
            write_literal_string(writer, bytes)?;
            writer.write_bytes(b" \"")
        }
        PdfOperatorVariant::ShowTextArray { elements } => {
            writer.write_byte(b'[')?;
            for (index, item) in elements.iter().enumerate() {
                if index > 0 {
                    writer.write_byte(b' ')?;
                }
                match item {
                    PdfTextItem::Text(bytes) => write_literal_string(writer, bytes)?,
                    PdfTextItem::Adjustment(adjustment) => {
                        write_real(writer, f64::from(*adjustment))?;
                    }
                }
            }
            writer.write_bytes(b"] TJ")
        }
        PdfOperatorVariant::SetCharacterSpacing { spacing } => {
            write_reals_and_op(writer, &[*spacing], b"Tc")
        }
        PdfOperatorVariant::SetWordSpacing { spacing } => {
            write_reals_and_op(writer, &[*spacing], b"Tw")
        }
        PdfOperatorVariant::SetHorizontalScaling { scale } => {
            write_reals_and_op(writer, &[*scale], b"Tz")
        }
        PdfOperatorVariant::SetLeading { leading } => {
            write_reals_and_op(writer, &[*leading], b"TL")
        }
        PdfOperatorVariant::SetFont { name, size } => {
            write_name(writer, name.as_bytes())?;
            writer.write_byte(b' ')?;
            write_real(writer, f64::from(*size))?;
            writer.write_bytes(b" Tf")
        }
        PdfOperatorVariant::SetRenderingMode { mode } => {
            write_integer(writer, i64::from(mode.as_pdf_code()))?;
            writer.write_bytes(b" Tr")
        }
        PdfOperatorVariant::SetTextRise { rise } => write_reals_and_op(writer, &[*rise], b"Ts"),
        PdfOperatorVariant::InvokeXObject { name } => {
            write_name(writer, name.as_bytes())?;
            writer.write_bytes(b" Do")
        }
        PdfOperatorVariant::BeginCompatibility => writer.write_bytes(b"BX"),
        PdfOperatorVariant::InlineImage(_) => Err(WriteError::UnsupportedOperator(
            "InlineImage cannot be serialized directly; embed an image XObject instead",
        )),
        PdfOperatorVariant::EndCompatibility => writer.write_bytes(b"EX"),
        PdfOperatorVariant::PaintShading { name } => {
            write_name(writer, name.as_bytes())?;
            writer.write_bytes(b" sh")
        }
        PdfOperatorVariant::SetCharWidthAndBoundingBox {
            wx,
            wy,
            llx,
            lly,
            urx,
            ury,
        } => write_reals_and_op(writer, &[*wx, *wy, *llx, *lly, *urx, *ury], b"d1"),
        PdfOperatorVariant::SetCharWidth { wx, wy } => {
            write_reals_and_op(writer, &[*wx, *wy], b"d0")
        }
        PdfOperatorVariant::SetRenderingIntent { intent } => {
            write_name(writer, intent.as_bytes())?;
            writer.write_bytes(b" ri")
        }
        PdfOperatorVariant::SetStrokeColorSpace { name } => {
            write_name(writer, name.as_bytes())?;
            writer.write_bytes(b" CS")
        }
        PdfOperatorVariant::SetNonStrokingColorSpace { name } => {
            write_name(writer, name.as_bytes())?;
            writer.write_bytes(b" cs")
        }
        PdfOperatorVariant::SetStrokingColor(operands) => {
            write_color_operands(writer, operands, "SC", "SCN")
        }
        PdfOperatorVariant::SetNonStrokingColor(operands) => {
            write_color_operands(writer, operands, "sc", "scn")
        }
    }
}

fn write_reals_and_op<W: Write>(
    writer: &mut CountingWriter<W>,
    values: &[f32],
    operator: &[u8],
) -> Result<(), WriteError> {
    for &value in values {
        write_real(writer, f64::from(value))?;
        writer.write_byte(b' ')?;
    }
    writer.write_bytes(operator)
}

fn expect_text_bytes<'a>(
    item: &'a PdfTextItem,
    operator: &'static str,
) -> Result<&'a [u8], WriteError> {
    match item {
        PdfTextItem::Text(bytes) => Ok(bytes),
        PdfTextItem::Adjustment(_) => Err(WriteError::InvalidOperatorOperand {
            operator,
            reason: "numeric adjustment is only valid inside a TJ text array",
        }),
    }
}

fn write_color_operands<W: Write>(
    writer: &mut CountingWriter<W>,
    operands: &ColorOperands,
    op_no_pattern: &'static str,
    op_with_pattern: &'static str,
) -> Result<(), WriteError> {
    if operands.components.is_empty() && operands.pattern.is_none() {
        return Err(WriteError::InvalidOperatorOperand {
            operator: op_no_pattern,
            reason: "color operator requires at least one component or pattern name",
        });
    }
    let mut wrote_any = false;
    for &component in operands.components.as_slice() {
        if wrote_any {
            writer.write_byte(b' ')?;
        }
        write_real(writer, f64::from(component))?;
        wrote_any = true;
    }
    if let Some(pattern) = &operands.pattern {
        if wrote_any {
            writer.write_byte(b' ')?;
        }
        write_name(writer, pattern.as_bytes())?;
        writer.write_byte(b' ')?;
        writer.write_bytes(op_with_pattern.as_bytes())
    } else {
        writer.write_byte(b' ')?;
        writer.write_bytes(op_no_pattern.as_bytes())
    }
}

/// Ergonomic builder for constructing PDF page content streams.
///
/// Accumulates [`PdfOperatorVariant`] operations and tracks referenced [`FontId`] and
/// [`ImageId`] handles so [`crate::DocumentBuilder`] can emit minimal per-page `/Resources`.
#[derive(Debug, Default, Clone)]
pub struct ContentBuilder {
    operators: Vec<PdfOperatorVariant>,
    used_fonts: BTreeSet<FontId>,
    used_images: BTreeSet<ImageId>,
}

impl ContentBuilder {
    /// Creates an empty content stream builder.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    // -- Graphics state -------------------------------------------------------

    /// Pushes the current graphics state onto the stack (`q`).
    pub fn save_state(&mut self) -> &mut Self {
        self.push(PdfOperatorVariant::SaveGraphicsState)
    }

    /// Pops the most recently saved graphics state from the stack (`Q`).
    pub fn restore_state(&mut self) -> &mut Self {
        self.push(PdfOperatorVariant::RestoreGraphicsState)
    }

    /// Concatenates `matrix` with the current transformation matrix (`cm`).
    pub fn concat_matrix(&mut self, matrix: Transform) -> &mut Self {
        self.push(PdfOperatorVariant::ConcatMatrix { matrix })
    }

    /// Sets the stroke line width in user space units (`w`).
    pub fn set_line_width(&mut self, width: f32) -> &mut Self {
        self.push(PdfOperatorVariant::SetLineWidth { width })
    }

    /// Sets the line cap style for open stroked paths (`J`).
    pub fn set_line_cap(&mut self, style: LineCap) -> &mut Self {
        self.push(PdfOperatorVariant::SetLineCapStyle { style })
    }

    /// Sets the line join style for stroked path corners (`j`).
    pub fn set_line_join(&mut self, style: LineJoin) -> &mut Self {
        self.push(PdfOperatorVariant::SetLineJoinStyle { style })
    }

    /// Sets the miter limit for mitered line joins (`M`).
    pub fn set_miter_limit(&mut self, limit: f32) -> &mut Self {
        self.push(PdfOperatorVariant::SetMiterLimit { limit })
    }

    /// Sets the stroke dash pattern and phase (`d`).
    pub fn set_dash(&mut self, array: impl Into<Vec<f32>>, phase: f32) -> &mut Self {
        self.push(PdfOperatorVariant::SetDashPattern {
            array: array.into(),
            phase,
        })
    }

    // -- Colors ---------------------------------------------------------------

    /// Sets the non-stroking (fill) color in `DeviceRGB` (`rg`).
    pub fn set_fill_rgb(&mut self, r: f32, g: f32, b: f32) -> &mut Self {
        self.push(PdfOperatorVariant::SetRGBFill { r, g, b })
    }

    /// Sets the stroking color in `DeviceRGB` (`RG`).
    pub fn set_stroke_rgb(&mut self, r: f32, g: f32, b: f32) -> &mut Self {
        self.push(PdfOperatorVariant::SetRGBStroke { r, g, b })
    }

    /// Sets the non-stroking (fill) color in `DeviceGray` (`g`).
    pub fn set_fill_gray(&mut self, gray: f32) -> &mut Self {
        self.push(PdfOperatorVariant::SetGrayFill { gray })
    }

    /// Sets the stroking color in `DeviceGray` (`G`).
    pub fn set_stroke_gray(&mut self, gray: f32) -> &mut Self {
        self.push(PdfOperatorVariant::SetGrayStroke { gray })
    }

    /// Sets the non-stroking (fill) color in `DeviceCMYK` (`k`).
    pub fn set_fill_cmyk(&mut self, c: f32, m: f32, y: f32, k: f32) -> &mut Self {
        self.push(PdfOperatorVariant::SetCMYKFill { c, m, y, k })
    }

    /// Sets the stroking color in `DeviceCMYK` (`K`).
    pub fn set_stroke_cmyk(&mut self, c: f32, m: f32, y: f32, k: f32) -> &mut Self {
        self.push(PdfOperatorVariant::SetCMYKStroke { c, m, y, k })
    }

    // -- Paths ----------------------------------------------------------------

    /// Begins a new subpath at `(x, y)` (`m`).
    pub fn move_to(&mut self, x: f32, y: f32) -> &mut Self {
        self.push(PdfOperatorVariant::MoveTo { x, y })
    }

    /// Appends a straight line segment to `(x, y)` (`l`).
    pub fn line_to(&mut self, x: f32, y: f32) -> &mut Self {
        self.push(PdfOperatorVariant::LineTo { x, y })
    }

    /// Appends a cubic Bézier curve to `(x3, y3)` with control points `(x1, y1)` and `(x2, y2)` (`c`).
    pub fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x3: f32, y3: f32) -> &mut Self {
        self.push(PdfOperatorVariant::CurveTo {
            x1,
            y1,
            x2,
            y2,
            x3,
            y3,
        })
    }

    /// Appends a complete rectangle subpath (`re`).
    pub fn rectangle(&mut self, x: f32, y: f32, width: f32, height: f32) -> &mut Self {
        self.push(PdfOperatorVariant::Rectangle {
            x,
            y,
            width,
            height,
        })
    }

    /// Closes the current subpath (`h`).
    pub fn close_path(&mut self) -> &mut Self {
        self.push(PdfOperatorVariant::ClosePath)
    }

    /// Strokes the current path (`S`).
    pub fn stroke(&mut self) -> &mut Self {
        self.push(PdfOperatorVariant::StrokePath)
    }

    /// Closes and strokes the current path (`s`).
    pub fn close_and_stroke(&mut self) -> &mut Self {
        self.push(PdfOperatorVariant::CloseStrokePath)
    }

    /// Fills the current path using the non-zero winding rule (`f`).
    pub fn fill(&mut self) -> &mut Self {
        self.push(PdfOperatorVariant::FillPathNonZero)
    }

    /// Fills the current path using the even-odd rule (`f*`).
    pub fn fill_even_odd(&mut self) -> &mut Self {
        self.push(PdfOperatorVariant::FillPathEvenOdd)
    }

    /// Fills and strokes the current path using the non-zero winding rule (`B`).
    pub fn fill_and_stroke(&mut self) -> &mut Self {
        self.push(PdfOperatorVariant::FillAndStrokePathNonZero)
    }

    /// Intersects the current clipping path with the current path using the non-zero winding rule (`W`).
    pub fn clip(&mut self) -> &mut Self {
        self.push(PdfOperatorVariant::ClipNonZero)
    }

    /// Ends the current path without filling or stroking (`n`).
    pub fn end_path(&mut self) -> &mut Self {
        self.push(PdfOperatorVariant::EndPath)
    }

    // -- Text -----------------------------------------------------------------

    /// Begins a text object (`BT`).
    pub fn begin_text(&mut self) -> &mut Self {
        self.push(PdfOperatorVariant::BeginText)
    }

    /// Ends a text object (`ET`).
    pub fn end_text(&mut self) -> &mut Self {
        self.push(PdfOperatorVariant::EndText)
    }

    /// Selects a font resource and size in points (`Tf`).
    pub fn set_font(&mut self, font: FontId, size: f32) -> &mut Self {
        self.used_fonts.insert(font);
        self.push(PdfOperatorVariant::SetFont {
            name: font.resource_name(),
            size,
        })
    }

    /// Moves to the next line offset by `(tx, ty)` (`Td`).
    pub fn move_text(&mut self, tx: f32, ty: f32) -> &mut Self {
        self.push(PdfOperatorVariant::MoveTextPosition { tx, ty })
    }

    /// Sets the text matrix and text line matrix (`Tm`).
    pub fn set_text_matrix(&mut self, matrix: Transform) -> &mut Self {
        self.push(PdfOperatorVariant::SetTextMatrix { matrix })
    }

    /// Sets the text leading (`TL`).
    pub fn set_leading(&mut self, leading: f32) -> &mut Self {
        self.push(PdfOperatorVariant::SetLeading { leading })
    }

    /// Moves to the start of the next line (`T*`).
    pub fn next_line(&mut self) -> &mut Self {
        self.push(PdfOperatorVariant::MoveToNextLine)
    }

    /// Encodes `text` with `WinAnsiEncoding` and emits a `Tj` operator.
    pub fn show_text(&mut self, text: &str) -> &mut Self {
        let encoded = encode_win_ansi(text);
        self.show_text_raw(encoded)
    }

    /// Emits a `Tj` operator with pre-encoded raw font character bytes.
    pub fn show_text_raw(&mut self, bytes: Vec<u8>) -> &mut Self {
        self.push(PdfOperatorVariant::ShowText {
            text: PdfTextItem::Text(InlineBytes::from(bytes)),
        })
    }

    /// Emits a `TJ` operator with text strings and positioning adjustments.
    pub fn show_text_array(&mut self, elements: Vec<PdfTextItem>) -> &mut Self {
        self.push(PdfOperatorVariant::ShowTextArray { elements })
    }

    /// Sets character spacing (`Tc`).
    pub fn set_char_spacing(&mut self, spacing: f32) -> &mut Self {
        self.push(PdfOperatorVariant::SetCharacterSpacing { spacing })
    }

    /// Sets word spacing (`Tw`).
    pub fn set_word_spacing(&mut self, spacing: f32) -> &mut Self {
        self.push(PdfOperatorVariant::SetWordSpacing { spacing })
    }

    /// Sets the text rendering mode (`Tr`).
    pub fn set_text_rendering_mode(&mut self, mode: TextRenderingMode) -> &mut Self {
        self.push(PdfOperatorVariant::SetRenderingMode { mode })
    }

    // -- Images ---------------------------------------------------------------

    /// Draws an embedded image XObject into the rectangle `(x, y, width, height)`.
    ///
    /// Emits `q`, `width 0 0 height x y cm`, `/ImN Do`, `Q`.
    pub fn draw_image(
        &mut self,
        image: ImageId,
        x: f32,
        y: f32,
        width: f32,
        height: f32,
    ) -> &mut Self {
        self.used_images.insert(image);
        self.save_state()
            .concat_matrix(Transform::from_row(width, 0.0, 0.0, height, x, y))
            .push(PdfOperatorVariant::InvokeXObject {
                name: image.resource_name(),
            })
            .restore_state()
    }

    // -- Raw escape hatch -----------------------------------------------------

    /// Appends a raw [`PdfOperatorVariant`] to the stream.
    pub fn push(&mut self, op: PdfOperatorVariant) -> &mut Self {
        self.operators.push(op);
        self
    }

    /// Returns the accumulated operators.
    #[must_use]
    pub fn operators(&self) -> &[PdfOperatorVariant] {
        &self.operators
    }

    /// Serializes all accumulated operators into PDF content-stream bytes.
    pub fn encode(&self) -> Result<Vec<u8>, WriteError> {
        let mut buffer = Vec::new();
        write_operators(&mut buffer, &self.operators)?;
        Ok(buffer)
    }

    /// Returns the set of [`FontId`] handles referenced via [`Self::set_font`].
    pub(crate) fn used_fonts(&self) -> &BTreeSet<FontId> {
        &self.used_fonts
    }

    /// Returns the set of [`ImageId`] handles referenced via [`Self::draw_image`].
    pub(crate) fn used_images(&self) -> &BTreeSet<ImageId> {
        &self.used_images
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    use pdf_content_stream::ContentStream;
    use pdf_content_stream_operators::{
        color_operators::ColorComponents, marked_content_operators::BeginMarkedContentWithProps,
    };
    use pdf_object_reader::pdf_name::PdfName;

    fn round_trip(ops: &[PdfOperatorVariant]) -> Vec<PdfOperatorVariant> {
        let mut bytes = Vec::new();
        write_operators(&mut bytes, ops).unwrap();
        ContentStream::parse(&bytes).operators
    }

    #[test]
    fn round_trips_all_serializable_operators() {
        let ops = vec![
            PdfOperatorVariant::SaveGraphicsState,
            PdfOperatorVariant::ConcatMatrix {
                matrix: Transform::from_row(2.0, 0.5, -0.25, 3.0, 10.0, 20.0),
            },
            PdfOperatorVariant::SetLineWidth { width: 1.5 },
            PdfOperatorVariant::SetLineCapStyle {
                style: LineCap::Round,
            },
            PdfOperatorVariant::SetLineJoinStyle {
                style: LineJoin::Bevel,
            },
            PdfOperatorVariant::SetMiterLimit { limit: 4.0 },
            PdfOperatorVariant::SetDashPattern {
                array: vec![3.0, 1.5],
                phase: 0.5,
            },
            PdfOperatorVariant::SetFlatnessTolerance { tolerance: 1.0 },
            PdfOperatorVariant::SetGraphicsStateFromDict {
                dict_name: PdfName::from_bytes(b"GS1"),
            },
            PdfOperatorVariant::SetRenderingIntent {
                intent: PdfName::from_bytes(b"Perceptual"),
            },
            PdfOperatorVariant::SetStrokeColorSpace {
                name: PdfName::from_bytes(b"DeviceRGB"),
            },
            PdfOperatorVariant::SetNonStrokingColorSpace {
                name: PdfName::from_bytes(b"Pattern"),
            },
            PdfOperatorVariant::SetStrokingColor(ColorOperands {
                components: ColorComponents::from([0.2, 0.4, 0.6]),
                pattern: None,
            }),
            PdfOperatorVariant::SetNonStrokingColor(ColorOperands {
                components: ColorComponents::from([0.5]),
                pattern: Some(PdfName::from_bytes(b"P1")),
            }),
            PdfOperatorVariant::SetGrayFill { gray: 0.25 },
            PdfOperatorVariant::SetGrayStroke { gray: 0.75 },
            PdfOperatorVariant::SetRGBFill {
                r: 1.0,
                g: 0.5,
                b: 0.0,
            },
            PdfOperatorVariant::SetRGBStroke {
                r: 0.0,
                g: 0.25,
                b: 0.75,
            },
            PdfOperatorVariant::SetCMYKFill {
                c: 0.1,
                m: 0.2,
                y: 0.3,
                k: 0.4,
            },
            PdfOperatorVariant::SetCMYKStroke {
                c: 0.4,
                m: 0.3,
                y: 0.2,
                k: 0.1,
            },
            PdfOperatorVariant::MoveTo { x: 10.0, y: 20.0 },
            PdfOperatorVariant::LineTo { x: 30.0, y: 40.0 },
            PdfOperatorVariant::CurveTo {
                x1: 1.0,
                y1: 2.0,
                x2: 3.0,
                y2: 4.0,
                x3: 5.0,
                y3: 6.0,
            },
            PdfOperatorVariant::CurveToV {
                x2: 7.0,
                y2: 8.0,
                x3: 9.0,
                y3: 10.0,
            },
            PdfOperatorVariant::CurveToY {
                x1: 11.0,
                y1: 12.0,
                x3: 13.0,
                y3: 14.0,
            },
            PdfOperatorVariant::ClosePath,
            PdfOperatorVariant::Rectangle {
                x: 0.0,
                y: 0.0,
                width: 100.0,
                height: 50.0,
            },
            PdfOperatorVariant::StrokePath,
            PdfOperatorVariant::CloseStrokePath,
            PdfOperatorVariant::FillPathNonZero,
            PdfOperatorVariant::FillPathEvenOdd,
            PdfOperatorVariant::FillAndStrokePathNonZero,
            PdfOperatorVariant::FillAndStrokePathEvenOdd,
            PdfOperatorVariant::CloseFillAndStrokePathNonZero,
            PdfOperatorVariant::CloseFillAndStrokePathEvenOdd,
            PdfOperatorVariant::ClipNonZero,
            PdfOperatorVariant::ClipEvenOdd,
            PdfOperatorVariant::EndPath,
            PdfOperatorVariant::BeginMarkedContent {
                tag: PdfName::from_bytes(b"Span"),
            },
            PdfOperatorVariant::BeginMarkedContentWithProps(BeginMarkedContentWithProps::new(
                PdfName::from_bytes(b"Artifact"),
                Some(PdfName::from_bytes(b"MC0")),
            )),
            PdfOperatorVariant::BeginMarkedContentWithProps(BeginMarkedContentWithProps::new(
                PdfName::from_bytes(b"Tag"),
                None,
            )),
            PdfOperatorVariant::EndMarkedContent,
            PdfOperatorVariant::BeginText,
            PdfOperatorVariant::SetFont {
                name: PdfName::from_bytes(b"F1"),
                size: 12.0,
            },
            PdfOperatorVariant::MoveTextPosition {
                tx: 72.0,
                ty: 720.0,
            },
            PdfOperatorVariant::MoveTextPositionAndSetLeading { tx: 0.0, ty: -14.0 },
            PdfOperatorVariant::SetTextMatrix {
                matrix: Transform::from_row(1.0, 0.0, 0.0, 1.0, 50.0, 600.0),
            },
            PdfOperatorVariant::SetLeading { leading: 14.0 },
            PdfOperatorVariant::SetCharacterSpacing { spacing: 0.5 },
            PdfOperatorVariant::SetWordSpacing { spacing: 1.25 },
            PdfOperatorVariant::SetHorizontalScaling { scale: 110.0 },
            PdfOperatorVariant::SetRenderingMode {
                mode: TextRenderingMode::FillAndStroke,
            },
            PdfOperatorVariant::SetTextRise { rise: 2.0 },
            PdfOperatorVariant::ShowText {
                text: PdfTextItem::Text(b"Hello (PDF)\\".into()),
            },
            PdfOperatorVariant::MoveToNextLine,
            PdfOperatorVariant::MoveNextLineShowText {
                text: PdfTextItem::Text(b"Line 2".into()),
            },
            PdfOperatorVariant::SetSpacingMoveShowText {
                word_spacing: 1.0,
                char_spacing: 0.25,
                text: PdfTextItem::Text(b"Line 3".into()),
            },
            PdfOperatorVariant::ShowTextArray {
                elements: vec![
                    PdfTextItem::Text(b"AV".into()),
                    PdfTextItem::Adjustment(-120.0),
                    PdfTextItem::Text(b"A".into()),
                ],
            },
            PdfOperatorVariant::EndText,
            PdfOperatorVariant::InvokeXObject {
                name: PdfName::from_bytes(b"Im1"),
            },
            PdfOperatorVariant::PaintShading {
                name: PdfName::from_bytes(b"Sh1"),
            },
            PdfOperatorVariant::SetCharWidth { wx: 500.0, wy: 0.0 },
            PdfOperatorVariant::SetCharWidthAndBoundingBox {
                wx: 500.0,
                wy: 0.0,
                llx: 0.0,
                lly: -200.0,
                urx: 500.0,
                ury: 800.0,
            },
            PdfOperatorVariant::BeginCompatibility,
            PdfOperatorVariant::EndCompatibility,
            PdfOperatorVariant::RestoreGraphicsState,
        ];

        let parsed = round_trip(&ops);
        assert_eq!(parsed.len(), ops.len());

        // Spot-check key structured operands after round-trip.
        assert!(matches!(
            parsed.get(1),
            Some(PdfOperatorVariant::ConcatMatrix { matrix })
                if *matrix == Transform::from_row(2.0, 0.5, -0.25, 3.0, 10.0, 20.0)
        ));
        assert!(matches!(
            parsed.get(3),
            Some(PdfOperatorVariant::SetLineCapStyle {
                style: LineCap::Round
            })
        ));
        assert!(matches!(
            parsed.get(4),
            Some(PdfOperatorVariant::SetLineJoinStyle {
                style: LineJoin::Bevel
            })
        ));
        assert!(matches!(
            parsed.get(53),
            Some(PdfOperatorVariant::ShowText {
                text: PdfTextItem::Text(bytes)
            }) if bytes.as_ref() == b"Hello (PDF)\\"
        ));
    }

    #[test]
    fn rejects_adjustment_in_single_string_text_operators() {
        let mut buf = Vec::new();
        for op in [
            PdfOperatorVariant::ShowText {
                text: PdfTextItem::Adjustment(10.0),
            },
            PdfOperatorVariant::MoveNextLineShowText {
                text: PdfTextItem::Adjustment(10.0),
            },
            PdfOperatorVariant::SetSpacingMoveShowText {
                word_spacing: 0.0,
                char_spacing: 0.0,
                text: PdfTextItem::Adjustment(10.0),
            },
        ] {
            let err = write_operator(&mut buf, &op).unwrap_err();
            assert!(matches!(err, WriteError::InvalidOperatorOperand { .. }));
        }
    }

    #[test]
    fn rejects_non_finite_operands() {
        let mut buf = Vec::new();
        let err = write_operator(
            &mut buf,
            &PdfOperatorVariant::MoveTo {
                x: f32::NAN,
                y: 0.0,
            },
        )
        .unwrap_err();
        assert!(matches!(err, WriteError::NonFiniteReal(_)));
    }

    #[test]
    fn content_builder_encodes_and_tracks_resources() {
        let font = FontId(0);
        let image = ImageId(1);
        let mut builder = ContentBuilder::new();
        builder
            .save_state()
            .set_fill_rgb(0.0, 0.5, 1.0)
            .rectangle(10.0, 20.0, 100.0, 50.0)
            .fill()
            .begin_text()
            .set_font(font, 14.0)
            .move_text(72.0, 700.0)
            .show_text("Caf\u{00E9} \u{20AC}")
            .end_text()
            .draw_image(image, 50.0, 50.0, 200.0, 100.0)
            .restore_state();

        assert!(builder.used_fonts().contains(&font));
        assert!(builder.used_images().contains(&image));

        let encoded = builder.encode().unwrap();
        let parsed = ContentStream::parse(&encoded).operators;
        assert_eq!(parsed.len(), builder.operators().len());
    }
}
