//! PDF syntax for content-stream operators.

use pdf_content_stream_operators::{
    PdfTextItem,
    color_operators::ColorOperands,
    marked_content_operators::{BeginMarkedContentWithProps, MarkedContentProperties},
    variants::PdfOperatorVariant,
};
use pdf_filter::{encode::CompressionLevel, filter::Filter};
use pdf_image::{InlineImage, InlineImageSamples};
use pdf_object_reader::{dictionary::Dictionary, object_variant::ObjectVariant, pdf_name::PdfName};
use pdf_object_writer::{ObjectSerializer, ObjectWriteResult};

use crate::error::ContentEncodeError;

/// Writes operators after their operands: the inverse of [`PdfOperatorVariant::read`].
pub struct OperatorEncoder<'a> {
    /// Writes the operands.
    serializer: ObjectSerializer<'a>,
}

impl<'a> OperatorEncoder<'a> {
    /// Creates an encoder appending to `output`.
    pub fn new(output: &'a mut Vec<u8>) -> Self {
        Self {
            serializer: ObjectSerializer::new(output),
        }
    }

    /// Writes `operators` in order.
    ///
    /// # Errors
    /// Fails when one of them cannot be written.
    pub fn write_all<'operator>(
        &mut self,
        operators: impl IntoIterator<Item = &'operator PdfOperatorVariant>,
    ) -> Result<(), ContentEncodeError> {
        operators
            .into_iter()
            .try_for_each(|operator| self.write(operator))
    }

    /// Writes one operator.
    ///
    /// # Errors
    /// Fails when an operand is not finite, or an inline image cannot be written so that it
    /// looks the same.
    fn write(&mut self, operator: &PdfOperatorVariant) -> Result<(), ContentEncodeError> {
        use PdfOperatorVariant as Operator;
        match operator {
            Operator::MoveTo { x, y } => self.numeric(&[*x, *y], b"m"),
            Operator::LineTo { x, y } => self.numeric(&[*x, *y], b"l"),
            Operator::CurveTo {
                x1,
                y1,
                x2,
                y2,
                x3,
                y3,
            } => self.numeric(&[*x1, *y1, *x2, *y2, *x3, *y3], b"c"),
            Operator::CurveToV { x2, y2, x3, y3 } => self.numeric(&[*x2, *y2, *x3, *y3], b"v"),
            Operator::CurveToY { x1, y1, x3, y3 } => self.numeric(&[*x1, *y1, *x3, *y3], b"y"),
            Operator::ClosePath => self.keyword(b"h"),
            Operator::Rectangle {
                x,
                y,
                width,
                height,
            } => self.numeric(&[*x, *y, *width, *height], b"re"),
            Operator::StrokePath => self.keyword(b"S"),
            Operator::CloseStrokePath => self.keyword(b"s"),
            Operator::FillPathNonZero => self.keyword(b"f"),
            Operator::FillPathEvenOdd => self.keyword(b"f*"),
            Operator::FillAndStrokePathNonZero => self.keyword(b"B"),
            Operator::FillAndStrokePathEvenOdd => self.keyword(b"B*"),
            Operator::CloseFillAndStrokePathNonZero => self.keyword(b"b"),
            Operator::CloseFillAndStrokePathEvenOdd => self.keyword(b"b*"),
            Operator::EndPath => self.keyword(b"n"),
            Operator::ClipNonZero => self.keyword(b"W"),
            Operator::ClipEvenOdd => self.keyword(b"W*"),
            Operator::SetGrayFill { gray } => self.numeric(&[*gray], b"g"),
            Operator::SetGrayStroke { gray } => self.numeric(&[*gray], b"G"),
            Operator::SetRGBFill { r, g, b } => self.numeric(&[*r, *g, *b], b"rg"),
            Operator::SetRGBStroke { r, g, b } => self.numeric(&[*r, *g, *b], b"RG"),
            Operator::SetCMYKFill { c, m, y, k } => self.numeric(&[*c, *m, *y, *k], b"k"),
            Operator::SetCMYKStroke { c, m, y, k } => self.numeric(&[*c, *m, *y, *k], b"K"),
            Operator::SetLineWidth { width } => self.numeric(&[*width], b"w"),
            Operator::SetLineCapStyle { style } => self.enumerated((*style).into(), b"J"),
            Operator::SetLineJoinStyle { style } => self.enumerated((*style).into(), b"j"),
            Operator::SetMiterLimit { limit } => self.numeric(&[*limit], b"M"),
            Operator::SetDashPattern { array, phase } => {
                self.serializer.begin_array();
                self.numbers(array)?;
                self.serializer.end_array();
                self.numeric(&[*phase], b"d")
            }
            Operator::SetFlatnessTolerance { tolerance } => self.numeric(&[*tolerance], b"i"),
            Operator::SetGraphicsStateFromDict { dict_name } => self.named(dict_name, b"gs"),
            Operator::SaveGraphicsState => self.keyword(b"q"),
            Operator::RestoreGraphicsState => self.keyword(b"Q"),
            Operator::ConcatMatrix { matrix } => self.numeric(&matrix.to_row(), b"cm"),
            Operator::BeginMarkedContent { tag } => self.named(tag, b"BMC"),
            Operator::BeginMarkedContentWithProps(content) => self.marked_content(content),
            Operator::EndMarkedContent => self.keyword(b"EMC"),
            Operator::BeginText => self.keyword(b"BT"),
            Operator::EndText => self.keyword(b"ET"),
            Operator::MoveTextPosition { tx, ty } => self.numeric(&[*tx, *ty], b"Td"),
            Operator::MoveTextPositionAndSetLeading { tx, ty } => self.numeric(&[*tx, *ty], b"TD"),
            Operator::SetTextMatrix { matrix } => self.numeric(&matrix.to_row(), b"Tm"),
            Operator::MoveToNextLine => self.keyword(b"T*"),
            Operator::ShowText { text } => self.text(text, b"Tj"),
            Operator::MoveNextLineShowText { text } => self.text(text, b"'"),
            Operator::SetSpacingMoveShowText {
                word_spacing,
                char_spacing,
                text,
            } => {
                self.numbers(&[*word_spacing, *char_spacing])?;
                self.text(text, b"\"")
            }
            Operator::ShowTextArray { elements } => {
                self.serializer.begin_array();
                for element in elements {
                    self.text_item(element)?;
                }
                self.serializer.end_array();
                self.keyword(b"TJ")
            }
            Operator::SetCharacterSpacing { spacing } => self.numeric(&[*spacing], b"Tc"),
            Operator::SetWordSpacing { spacing } => self.numeric(&[*spacing], b"Tw"),
            Operator::SetHorizontalScaling { scale } => self.numeric(&[*scale], b"Tz"),
            Operator::SetLeading { leading } => self.numeric(&[*leading], b"TL"),
            Operator::SetFont { name, size } => {
                self.serializer.write_name(name.as_bytes())?;
                self.numeric(&[*size], b"Tf")
            }
            Operator::SetRenderingMode { mode } => self.enumerated((*mode).into(), b"Tr"),
            Operator::SetTextRise { rise } => self.numeric(&[*rise], b"Ts"),
            Operator::InvokeXObject { name } => self.named(name, b"Do"),
            Operator::BeginCompatibility => self.keyword(b"BX"),
            Operator::InlineImage(image) => self.inline_image(image),
            Operator::EndCompatibility => self.keyword(b"EX"),
            Operator::PaintShading { name } => self.named(name, b"sh"),
            Operator::SetCharWidthAndBoundingBox {
                wx,
                wy,
                llx,
                lly,
                urx,
                ury,
            } => self.numeric(&[*wx, *wy, *llx, *lly, *urx, *ury], b"d1"),
            Operator::SetCharWidth { wx, wy } => self.numeric(&[*wx, *wy], b"d0"),
            Operator::SetRenderingIntent { intent } => self.named(intent, b"ri"),
            Operator::SetStrokeColorSpace { name } => self.named(name, b"CS"),
            Operator::SetNonStrokingColorSpace { name } => self.named(name, b"cs"),
            Operator::SetStrokingColor(color) => self.color(color, b"SCN"),
            Operator::SetNonStrokingColor(color) => self.color(color, b"scn"),
        }
    }

    /// Writes the operator keyword, which ends the operation.
    fn keyword(&mut self, keyword: &[u8]) -> Result<(), ContentEncodeError> {
        self.serializer.write_token(keyword);
        self.serializer.end_line();
        Ok(())
    }

    /// Writes number operands.
    fn numbers(&mut self, operands: &[f32]) -> ObjectWriteResult<()> {
        operands
            .iter()
            .try_for_each(|operand| self.serializer.write_real(*operand))
    }

    /// Writes an operator that ends with number operands.
    fn numeric(&mut self, operands: &[f32], keyword: &[u8]) -> Result<(), ContentEncodeError> {
        self.numbers(operands)?;
        self.keyword(keyword)
    }

    /// Writes an operator that takes the number of an enumerated value.
    fn enumerated(&mut self, value: u8, keyword: &[u8]) -> Result<(), ContentEncodeError> {
        self.serializer.write_number(value)?;
        self.keyword(keyword)
    }

    /// Writes an operator that takes a name.
    fn named(&mut self, name: &PdfName, keyword: &[u8]) -> Result<(), ContentEncodeError> {
        self.serializer.write_name(name.as_bytes())?;
        self.keyword(keyword)
    }

    /// Writes an operator that ends with a text operand.
    fn text(&mut self, text: &PdfTextItem, keyword: &[u8]) -> Result<(), ContentEncodeError> {
        self.text_item(text)?;
        self.keyword(keyword)
    }

    /// Writes a string to show or a position adjustment.
    fn text_item(&mut self, item: &PdfTextItem) -> ObjectWriteResult<()> {
        match item {
            PdfTextItem::Text(bytes) => {
                self.serializer.write_literal_string(bytes);
                Ok(())
            }
            PdfTextItem::Adjustment(adjustment) => self.serializer.write_real(*adjustment),
        }
    }

    /// Writes an operator that selects a color by its components, a pattern or both.
    fn color(&mut self, color: &ColorOperands, keyword: &[u8]) -> Result<(), ContentEncodeError> {
        self.numbers(&color.components)?;
        if let Some(pattern) = &color.pattern {
            self.serializer.write_name(pattern.as_bytes())?;
        }
        self.keyword(keyword)
    }

    /// Writes an inline image from its decoded samples, compressed without loss.
    ///
    /// The data is in hexadecimal digits, which cannot be mistaken for the `EI` that ends it.
    fn inline_image(&mut self, image: &InlineImage) -> Result<(), ContentEncodeError> {
        let InlineImageSamples {
            mut dictionary,
            samples,
        } = image.to_samples()?;
        let filters = [b"AHx".as_slice(), b"Fl"].map(ObjectVariant::name_from_bytes);
        dictionary.insert(b"Filter", ObjectVariant::Array(Vec::from(filters).into()));
        let data = Filter::FlateDecode.encode(&samples, CompressionLevel::default())?;
        self.serializer.write_token(b"BI");
        self.serializer.write_entries(dictionary.iter())?;
        self.keyword(b"ID")?;
        self.serializer.write_hexadecimal_data(&data)?;
        self.serializer.end_line();
        self.keyword(b"EI")
    }

    /// Writes the start of marked content. A property list that could not be read becomes an
    /// empty one, since the operator requires the operand.
    fn marked_content(
        &mut self,
        content: &BeginMarkedContentWithProps,
    ) -> Result<(), ContentEncodeError> {
        self.serializer.write_name(content.tag())?;
        match content.property_list() {
            Some(MarkedContentProperties::Named(name)) => {
                self.serializer.write_name(name.as_bytes())?;
            }
            Some(MarkedContentProperties::Inline(properties)) => {
                self.serializer.write_dictionary(properties)?;
            }
            None => self.serializer.write_dictionary(&Dictionary::default())?,
        }
        self.keyword(b"BDC")
    }
}
