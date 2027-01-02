use std::sync::Arc;

use pdf_image::{InlineDataEnd, InlineImage, InlineImageHeader, PdfImage};
use pdf_object_reader::{
    ArrayContext, EmptySource, ObjectAccess, ReadSession, object_variant::ObjectVariant,
};
use pdf_parser::Cursor;
use pdf_parser::character_class::is_pdf_regular_character;
use pdf_parser::error::ParserError;
use pdf_parser::parser::PdfParser;

use pdf_content_stream_operators::{error::PdfOperatorError, variants::PdfOperatorVariant};

/// Incrementally parses a content stream, which may span several streams, into PDF
/// operators.
///
/// The operand buffer is reused across operator boundaries. One parser reads every stream
/// of the content, so an operator's operands can end one stream and the operator start
/// the next.
pub(super) struct OperatorStreamParser<'a, 'out, 'session, 'reader> {
    parser: PdfParser<'a>,
    session: &'session mut ReadSession<'reader, EmptySource>,
    operands: Vec<ObjectVariant>,
    out: &'out mut Vec<PdfOperatorVariant>,
}

impl<'a, 'out, 'session, 'reader> OperatorStreamParser<'a, 'out, 'session, 'reader> {
    /// Creates a parser that reads the content `parser` reads.
    ///
    /// Operators read their operands in place through `session`.
    pub(super) fn new(
        parser: PdfParser<'a>,
        session: &'session mut ReadSession<'reader, EmptySource>,
        out: &'out mut Vec<PdfOperatorVariant>,
    ) -> Self {
        Self {
            parser,
            session,
            // Preallocated because PDF operators typically have a small fixed number of
            // operands.
            operands: Vec::with_capacity(6),
            out,
        }
    }

    /// Parses the next operand or operator from the content.
    ///
    /// Returns `false` when the content is exhausted, and `true` after consuming one
    /// item. Malformed items are dropped.
    pub(super) fn parse_next_item(&mut self) -> bool {
        self.parser.skip_whitespace_and_all_comments();

        let Some(next_byte) = self.parser.peek_byte() else {
            return false;
        };

        let item_start = self.parser.cursor();
        let result = if next_item_is_operator(next_byte) {
            self.parse_operator_from_stream()
        } else {
            self.parse_operand(next_byte)
        };

        if result.is_err() {
            self.recover_after_malformed_item(item_start);
        }
        true
    }

    /// Parses one operand object and appends it to the reusable operand buffer.
    fn parse_operand(&mut self, first_byte: u8) -> Result<(), PdfOperatorError> {
        let value = if matches!(first_byte, b'+' | b'-' | b'.' | b'0'..=b'9') {
            self.parser.parse_number()?
        } else {
            self.parser.parse_object()?
        };
        self.operands.push(value);
        Ok(())
    }

    /// Parses the next operator token and reads it from the collected operands.
    ///
    /// An inline image (`BI`) is parsed from the stream bytes that follow it.
    /// An unknown operator, or one whose operands do not decode, is dropped.
    fn parse_operator_from_stream(&mut self) -> Result<(), PdfOperatorError> {
        let name = self.parser.read_operator_name()?;
        let operator = if name == b"BI" {
            Some(PdfOperatorVariant::InlineImage(Arc::new(
                self.parse_inline_image()?,
            )))
        } else {
            PdfOperatorVariant::read(name, &mut ArrayContext::new(&self.operands, self.session))
                .ok()
                .flatten()
        };

        if let Some(operator) = operator {
            self.out.push(operator);
        }
        self.operands.clear();
        Ok(())
    }

    /// Parses an inline image after its `BI` operator, through `EI`.
    ///
    /// The data is consumed before the image is read, so an image whose dictionary does
    /// not decode still leaves the parser after its data.
    fn parse_inline_image(&mut self) -> Result<InlineImage, ParserError> {
        let header = InlineImageHeader::from(self.parser.parse_inline_image_dictionary()?);
        let InlineDataEnd(end) = self.session.read(header.object())?;
        let data = self.parser.parse_inline_image_data(end)?;
        PdfImage::inline(header, data, self.session)
            .map_err(|error| ParserError::InlineImageError(error.to_string()))
    }

    /// Drops malformed syntax and guarantees the parser can try the next byte.
    ///
    /// An item that made no progress, or that ran to the end of its stream, such as an
    /// unterminated string, resumes one byte after its start, so the operators after it
    /// are still read.
    fn recover_after_malformed_item(&mut self, item_start: Cursor) {
        self.operands.clear();

        if self.parser.cursor() <= item_start || self.parser.remaining_input().is_empty() {
            self.parser.seek_cursor(item_start.next_byte());
        }
    }
}

/// Returns whether a regular-character token starts an operator rather than a
/// numeric operand.
fn next_item_is_operator(byte: u8) -> bool {
    is_pdf_regular_character(byte) && !matches!(byte, b'+' | b'-' | b'.' | b'0'..=b'9')
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use pdf_object_reader::ObjectReader;

    use super::*;

    #[test]
    fn next_item_is_operator_rejects_numeric_prefixes() {
        for byte in *b"+-.09" {
            assert!(
                !next_item_is_operator(byte),
                "byte {byte:?} should be an operand"
            );
        }

        for byte in *b"qB*@" {
            assert!(
                next_item_is_operator(byte),
                "byte {byte:?} should be an operator"
            );
        }
    }

    #[test]
    fn read_operator_reads_operands_in_place() {
        let operands = vec![ObjectVariant::Integer(10), ObjectVariant::Integer(20)];
        let reader = ObjectReader::new(EmptySource);

        let operator = PdfOperatorVariant::read(
            b"m",
            &mut ArrayContext::new(&operands, &mut reader.session()),
        );

        assert!(matches!(
            operator,
            Ok(Some(PdfOperatorVariant::MoveTo { .. }))
        ));
        assert_eq!(operands.len(), 2);
    }

    #[test]
    fn read_operator_takes_last_operands_of_fixed_arity_operator_without_consuming_buffer() {
        let operands = vec![
            ObjectVariant::Integer(1),
            ObjectVariant::Integer(2),
            ObjectVariant::Integer(3),
        ];
        let reader = ObjectReader::new(EmptySource);

        let operator = PdfOperatorVariant::read(
            b"m",
            &mut ArrayContext::new(&operands, &mut reader.session()),
        );

        assert!(matches!(
            operator,
            Ok(Some(PdfOperatorVariant::MoveTo { x: 2.0, y: 3.0 }))
        ));
        assert_eq!(operands.len(), 3);
        assert_eq!(operands.first(), Some(&ObjectVariant::Integer(1)));
    }

    #[test]
    fn parse_next_item_skips_unknown_operator_and_clears_pending_operands() {
        let mut out = Vec::new();
        let reader = ObjectReader::new(EmptySource);
        let mut session = reader.session();
        let mut parser = OperatorStreamParser::new(
            PdfParser::from(b"unknown q".as_slice()),
            &mut session,
            &mut out,
        );
        parser.operands.push(ObjectVariant::Integer(1));

        assert!(parser.parse_next_item());

        assert!(parser.operands.is_empty());
        assert!(parser.out.is_empty());

        assert!(parser.parse_next_item());
        assert!(matches!(
            parser.out.first(),
            Some(PdfOperatorVariant::SaveGraphicsState)
        ));
    }

    #[test]
    fn parse_next_item_parses_inline_image_and_resumes_after_it() {
        let mut out = Vec::new();
        let reader = ObjectReader::new(EmptySource);
        let mut session = reader.session();
        let mut parser = OperatorStreamParser::new(
            PdfParser::from(b"BI /W 1 /H 1 /BPC 8 /CS /G ID x\nEI Q".as_slice()),
            &mut session,
            &mut out,
        );

        assert!(parser.parse_next_item());
        assert_eq!(parser.out.len(), 1);
        let cloned = parser
            .out
            .first()
            .cloned()
            .expect("parsed operator should be present");
        match (parser.out.first(), &cloned) {
            (
                Some(PdfOperatorVariant::InlineImage(image)),
                PdfOperatorVariant::InlineImage(cloned_image),
            ) => {
                assert_eq!(image.shared_data().as_ref(), b"x\n");
                assert!(std::sync::Arc::ptr_eq(image, cloned_image));
            }
            other => panic!("expected inline image, got {other:?}"),
        }

        assert!(parser.parse_next_item());
        assert!(matches!(
            parser.out.get(1),
            Some(PdfOperatorVariant::RestoreGraphicsState)
        ));
    }

    #[test]
    fn parse_next_item_stops_cleanly_on_truncated_trailing_operand() {
        let mut out = Vec::new();
        let reader = ObjectReader::new(EmptySource);
        let mut session = reader.session();
        let mut parser = OperatorStreamParser::new(
            PdfParser::from(b"0 j 0 J [ ".as_slice()),
            &mut session,
            &mut out,
        );

        while parser.parse_next_item() {}

        assert!(parser.operands.is_empty());
        assert_eq!(parser.out.len(), 2);
        assert!(matches!(
            parser.out.first(),
            Some(PdfOperatorVariant::SetLineJoinStyle { .. })
        ));
        assert!(matches!(
            parser.out.get(1),
            Some(PdfOperatorVariant::SetLineCapStyle { .. })
        ));
    }

    #[test]
    fn parse_next_item_recovers_from_leading_invalid_delimiter() {
        let mut out = Vec::new();
        let reader = ObjectReader::new(EmptySource);
        let mut session = reader.session();
        let mut parser =
            OperatorStreamParser::new(PdfParser::from(b") q".as_slice()), &mut session, &mut out);

        while parser.parse_next_item() {}

        assert!(parser.operands.is_empty());
        assert_eq!(parser.out.len(), 1);
        assert!(matches!(
            parser.out.first(),
            Some(PdfOperatorVariant::SaveGraphicsState)
        ));
    }

    #[test]
    fn parse_next_item_recovers_from_corrupt_operand_before_valid_operator() {
        let mut out = Vec::new();
        let reader = ObjectReader::new(EmptySource);
        let mut session = reader.session();
        let mut parser = OperatorStreamParser::new(
            PdfParser::from(b"[ ) 0 J".as_slice()),
            &mut session,
            &mut out,
        );

        while parser.parse_next_item() {}

        assert!(parser.operands.is_empty());
        assert_eq!(parser.out.len(), 1);
        assert!(matches!(
            parser.out.first(),
            Some(PdfOperatorVariant::SetLineCapStyle { .. })
        ));
    }

    #[test]
    fn numeric_operands_recover_from_top_level_reference_syntax() {
        let mut out = Vec::new();
        let reader = ObjectReader::new(EmptySource);
        let mut session = reader.session();
        let mut parser = OperatorStreamParser::new(
            PdfParser::from(b"1 0 R q".as_slice()),
            &mut session,
            &mut out,
        );

        while parser.parse_next_item() {}

        assert_eq!(parser.out.len(), 1);
        assert!(matches!(
            parser.out.first(),
            Some(PdfOperatorVariant::SaveGraphicsState)
        ));
    }

    #[test]
    fn generic_operands_keep_nested_indirect_references() {
        let mut out = Vec::new();
        let reader = ObjectReader::new(EmptySource);
        let mut session = reader.session();
        let mut parser = OperatorStreamParser::new(
            PdfParser::from(b"/Tag << /Ref 5 0 R >> BDC EMC".as_slice()),
            &mut session,
            &mut out,
        );

        while parser.parse_next_item() {}

        assert_eq!(parser.out.len(), 2);
        assert!(matches!(
            parser.out.first(),
            Some(PdfOperatorVariant::BeginMarkedContentWithProps(_))
        ));
        assert!(matches!(
            parser.out.get(1),
            Some(PdfOperatorVariant::EndMarkedContent)
        ));
    }

    #[test]
    fn parse_next_item_recovers_from_invalid_operator_operand_value() {
        let mut out = Vec::new();
        let reader = ObjectReader::new(EmptySource);
        let mut session = reader.session();
        let mut parser =
            OperatorStreamParser::new(PdfParser::from(b"9 J q".as_slice()), &mut session, &mut out);
        let original_capacity = parser.operands.capacity();

        while parser.parse_next_item() {}

        assert!(parser.operands.is_empty());
        assert_eq!(parser.operands.capacity(), original_capacity);
        assert_eq!(parser.out.len(), 1);
        assert!(matches!(
            parser.out.first(),
            Some(PdfOperatorVariant::SaveGraphicsState)
        ));
    }

    #[test]
    fn parse_next_item_recovers_from_malformed_inline_image() {
        let mut out = Vec::new();
        let reader = ObjectReader::new(EmptySource);
        let mut session = reader.session();
        let mut parser = OperatorStreamParser::new(
            PdfParser::from(b"BI /W 1 /H 1 ID abc Q".as_slice()),
            &mut session,
            &mut out,
        );

        while parser.parse_next_item() {}

        assert!(parser.operands.is_empty());
        assert_eq!(parser.out.len(), 1);
        assert!(matches!(
            parser.out.first(),
            Some(PdfOperatorVariant::RestoreGraphicsState)
        ));
    }

    #[test]
    fn parse_next_item_skips_untokenized_delimiters() {
        let mut out = Vec::new();
        let reader = ObjectReader::new(EmptySource);
        let mut session = reader.session();
        let mut parser =
            OperatorStreamParser::new(PdfParser::from(b"} { q".as_slice()), &mut session, &mut out);

        while parser.parse_next_item() {}

        assert!(parser.operands.is_empty());
        assert_eq!(parser.out.len(), 1);
        assert!(matches!(
            parser.out.first(),
            Some(PdfOperatorVariant::SaveGraphicsState)
        ));
    }

    #[test]
    fn parse_next_item_reads_inline_image_ending_directly_after_binary_data() {
        let mut out = Vec::new();
        let reader = ObjectReader::new(EmptySource);
        let mut session = reader.session();
        let mut parser = OperatorStreamParser::new(
            PdfParser::from(
                b"BI /IM true /W 8 /H 1 /F /CCF /DP << /K -1 /Columns 8 >> ID \x01}\x10EI\nQ"
                    .as_slice(),
            ),
            &mut session,
            &mut out,
        );

        while parser.parse_next_item() {}

        assert!(parser.operands.is_empty());
        assert_eq!(parser.out.len(), 2);
        assert!(matches!(
            parser.out.first(),
            Some(PdfOperatorVariant::InlineImage(_))
        ));
        assert!(matches!(
            parser.out.get(1),
            Some(PdfOperatorVariant::RestoreGraphicsState)
        ));
    }
}
