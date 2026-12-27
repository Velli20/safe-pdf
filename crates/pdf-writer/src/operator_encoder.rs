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

use crate::{error::WriteResult, object_serializer::ObjectSerializer};

/// Writes operators after their operands: the inverse of [`PdfOperatorVariant::read`].
pub(crate) struct OperatorEncoder<'a> {
    /// Writes the operands.
    serializer: ObjectSerializer<'a>,
}

impl<'a> OperatorEncoder<'a> {
    /// Creates an encoder appending to `output`.
    pub(crate) fn new(output: &'a mut Vec<u8>) -> Self {
        Self {
            serializer: ObjectSerializer::new(output),
        }
    }

    /// Writes one operator.
    ///
    /// # Errors
    /// Fails when an operand is not finite, or an inline image cannot be written so that it
    /// looks the same.
    pub(crate) fn write(&mut self, operator: &PdfOperatorVariant) -> WriteResult<()> {
        use PdfOperatorVariant as Operator;
        match operator {
            Operator::MoveTo { x, y } => self.numeric(&[*x, *y], "m"),
            Operator::LineTo { x, y } => self.numeric(&[*x, *y], "l"),
            Operator::CurveTo {
                x1,
                y1,
                x2,
                y2,
                x3,
                y3,
            } => self.numeric(&[*x1, *y1, *x2, *y2, *x3, *y3], "c"),
            Operator::CurveToV { x2, y2, x3, y3 } => self.numeric(&[*x2, *y2, *x3, *y3], "v"),
            Operator::CurveToY { x1, y1, x3, y3 } => self.numeric(&[*x1, *y1, *x3, *y3], "y"),
            Operator::ClosePath => self.keyword("h"),
            Operator::Rectangle {
                x,
                y,
                width,
                height,
            } => self.numeric(&[*x, *y, *width, *height], "re"),
            Operator::StrokePath => self.keyword("S"),
            Operator::CloseStrokePath => self.keyword("s"),
            Operator::FillPathNonZero => self.keyword("f"),
            Operator::FillPathEvenOdd => self.keyword("f*"),
            Operator::FillAndStrokePathNonZero => self.keyword("B"),
            Operator::FillAndStrokePathEvenOdd => self.keyword("B*"),
            Operator::CloseFillAndStrokePathNonZero => self.keyword("b"),
            Operator::CloseFillAndStrokePathEvenOdd => self.keyword("b*"),
            Operator::EndPath => self.keyword("n"),
            Operator::ClipNonZero => self.keyword("W"),
            Operator::ClipEvenOdd => self.keyword("W*"),
            Operator::SetGrayFill { gray } => self.numeric(&[*gray], "g"),
            Operator::SetGrayStroke { gray } => self.numeric(&[*gray], "G"),
            Operator::SetRGBFill { r, g, b } => self.numeric(&[*r, *g, *b], "rg"),
            Operator::SetRGBStroke { r, g, b } => self.numeric(&[*r, *g, *b], "RG"),
            Operator::SetCMYKFill { c, m, y, k } => self.numeric(&[*c, *m, *y, *k], "k"),
            Operator::SetCMYKStroke { c, m, y, k } => self.numeric(&[*c, *m, *y, *k], "K"),
            Operator::SetLineWidth { width } => self.numeric(&[*width], "w"),
            Operator::SetLineCapStyle { style } => self.enumerated((*style).into(), "J"),
            Operator::SetLineJoinStyle { style } => self.enumerated((*style).into(), "j"),
            Operator::SetMiterLimit { limit } => self.numeric(&[*limit], "M"),
            Operator::SetDashPattern { array, phase } => {
                self.serializer.write_token(format_args!("["))?;
                self.numbers(array)?;
                self.serializer.write_token(format_args!("]"))?;
                self.numeric(&[*phase], "d")
            }
            Operator::SetFlatnessTolerance { tolerance } => self.numeric(&[*tolerance], "i"),
            Operator::SetGraphicsStateFromDict { dict_name } => self.named(dict_name, "gs"),
            Operator::SaveGraphicsState => self.keyword("q"),
            Operator::RestoreGraphicsState => self.keyword("Q"),
            Operator::ConcatMatrix { matrix } => self.numeric(&matrix.to_row(), "cm"),
            Operator::BeginMarkedContent { tag } => self.named(tag, "BMC"),
            Operator::BeginMarkedContentWithProps(content) => self.marked_content(content),
            Operator::EndMarkedContent => self.keyword("EMC"),
            Operator::BeginText => self.keyword("BT"),
            Operator::EndText => self.keyword("ET"),
            Operator::MoveTextPosition { tx, ty } => self.numeric(&[*tx, *ty], "Td"),
            Operator::MoveTextPositionAndSetLeading { tx, ty } => self.numeric(&[*tx, *ty], "TD"),
            Operator::SetTextMatrix { matrix } => self.numeric(&matrix.to_row(), "Tm"),
            Operator::MoveToNextLine => self.keyword("T*"),
            Operator::ShowText { text } => self.text(text, "Tj"),
            Operator::MoveNextLineShowText { text } => self.text(text, "'"),
            Operator::SetSpacingMoveShowText {
                word_spacing,
                char_spacing,
                text,
            } => {
                self.numbers(&[*word_spacing, *char_spacing])?;
                self.text(text, "\"")
            }
            Operator::ShowTextArray { elements } => {
                self.serializer.write_token(format_args!("["))?;
                for element in elements {
                    self.text_item(element)?;
                }
                self.serializer.write_token(format_args!("]"))?;
                self.keyword("TJ")
            }
            Operator::SetCharacterSpacing { spacing } => self.numeric(&[*spacing], "Tc"),
            Operator::SetWordSpacing { spacing } => self.numeric(&[*spacing], "Tw"),
            Operator::SetHorizontalScaling { scale } => self.numeric(&[*scale], "Tz"),
            Operator::SetLeading { leading } => self.numeric(&[*leading], "TL"),
            Operator::SetFont { name, size } => {
                self.serializer.write_name(name.as_bytes())?;
                self.numeric(&[*size], "Tf")
            }
            Operator::SetRenderingMode { mode } => self.enumerated((*mode).into(), "Tr"),
            Operator::SetTextRise { rise } => self.numeric(&[*rise], "Ts"),
            Operator::InvokeXObject { name } => self.named(name, "Do"),
            Operator::BeginCompatibility => self.keyword("BX"),
            Operator::InlineImage(image) => self.inline_image(image),
            Operator::EndCompatibility => self.keyword("EX"),
            Operator::PaintShading { name } => self.named(name, "sh"),
            Operator::SetCharWidthAndBoundingBox {
                wx,
                wy,
                llx,
                lly,
                urx,
                ury,
            } => self.numeric(&[*wx, *wy, *llx, *lly, *urx, *ury], "d1"),
            Operator::SetCharWidth { wx, wy } => self.numeric(&[*wx, *wy], "d0"),
            Operator::SetRenderingIntent { intent } => self.named(intent, "ri"),
            Operator::SetStrokeColorSpace { name } => self.named(name, "CS"),
            Operator::SetNonStrokingColorSpace { name } => self.named(name, "cs"),
            Operator::SetStrokingColor(color) => self.color(color, "SCN"),
            Operator::SetNonStrokingColor(color) => self.color(color, "scn"),
        }
    }

    /// Writes the operator keyword, which ends the operation.
    fn keyword(&mut self, keyword: &str) -> WriteResult<()> {
        self.serializer.write_token(format_args!("{keyword}"))?;
        self.serializer.end_line();
        Ok(())
    }

    /// Writes number operands.
    fn numbers(&mut self, operands: &[f32]) -> WriteResult<()> {
        operands
            .iter()
            .try_for_each(|operand| self.serializer.write_real(*operand))
    }

    /// Writes an operator that ends with number operands.
    fn numeric(&mut self, operands: &[f32], keyword: &str) -> WriteResult<()> {
        self.numbers(operands)?;
        self.keyword(keyword)
    }

    /// Writes an operator that takes the number of an enumerated value.
    fn enumerated(&mut self, value: u8, keyword: &str) -> WriteResult<()> {
        self.serializer.write_token(format_args!("{value}"))?;
        self.keyword(keyword)
    }

    /// Writes an operator that takes a name.
    fn named(&mut self, name: &PdfName, keyword: &str) -> WriteResult<()> {
        self.serializer.write_name(name.as_bytes())?;
        self.keyword(keyword)
    }

    /// Writes an operator that ends with a text operand.
    fn text(&mut self, text: &PdfTextItem, keyword: &str) -> WriteResult<()> {
        self.text_item(text)?;
        self.keyword(keyword)
    }

    /// Writes a string to show or a position adjustment.
    fn text_item(&mut self, item: &PdfTextItem) -> WriteResult<()> {
        match item {
            PdfTextItem::Text(bytes) => {
                self.serializer.write_literal_string(bytes);
                Ok(())
            }
            PdfTextItem::Adjustment(adjustment) => self.serializer.write_real(*adjustment),
        }
    }

    /// Writes an operator that selects a color by its components, a pattern or both.
    fn color(&mut self, color: &ColorOperands, keyword: &str) -> WriteResult<()> {
        self.numbers(&color.components)?;
        if let Some(pattern) = &color.pattern {
            self.serializer.write_name(pattern.as_bytes())?;
        }
        self.keyword(keyword)
    }

    /// Writes an inline image from its decoded samples, compressed without loss.
    fn inline_image(&mut self, image: &InlineImage) -> WriteResult<()> {
        let InlineImageSamples {
            mut dictionary,
            samples,
        } = image.to_samples()?;
        let filters = [b"AHx".as_slice(), b"Fl"].map(ObjectVariant::name_from_bytes);
        dictionary.insert(b"Filter", ObjectVariant::Array(Vec::from(filters).into()));
        let data = Filter::FlateDecode.encode(&samples, CompressionLevel::default())?;
        self.serializer.write_inline_image(&dictionary, &data)?;
        self.serializer.end_line();
        Ok(())
    }

    /// Writes the start of marked content. A property list that could not be read becomes an
    /// empty one, since the operator requires the operand.
    fn marked_content(&mut self, content: &BeginMarkedContentWithProps) -> WriteResult<()> {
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
        self.keyword("BDC")
    }
}
