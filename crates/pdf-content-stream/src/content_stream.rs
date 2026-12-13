use crate::operator_stream_parser::OperatorStreamParser;
use pdf_content_stream_operators::variants::PdfOperatorVariant;
use pdf_object_reader::{
    EmptySource, FromPdfObject, ObjectAccess, ObjectContext, ObjectReader, ReadResult,
    object_kind::ObjectKind, stream::StreamObject,
};
use pdf_parser::{Segments, parser::PdfParser};
use std::ops::Range;

/// Represents one materialized PDF content stream as parsed operators.
#[derive(Default)]
pub struct ContentStream {
    /// The parsed drawing operators from the content stream.
    pub operators: Vec<PdfOperatorVariant>,
}

impl ContentStream {
    /// Parses the content written in `bytes`, best-effort, as a stream does: malformed
    /// syntax is dropped and the operators recovered around it are kept.
    #[must_use]
    pub fn parse(bytes: &[u8]) -> Self {
        Self {
            operators: parse_operators(&Segments::new(&[bytes])),
        }
    }

    /// The range of operators from the first marked-content begin tagged `tag` up to, not
    /// including, the end that closes it; up to the last operator when it is not closed.
    #[must_use]
    pub fn marked_content_span(&self, tag: &[u8]) -> Option<Range<usize>> {
        let start = self.operators.iter().position(|operator| match operator {
            PdfOperatorVariant::BeginMarkedContent { tag: begin } => begin.as_bytes() == tag,
            PdfOperatorVariant::BeginMarkedContentWithProps(begin) => begin.tag() == tag,
            _ => false,
        })?;
        let mut depth = 0_usize;
        let len = self
            .operators
            .get(start..)
            .unwrap_or_default()
            .iter()
            .position(|operator| {
                match operator {
                    PdfOperatorVariant::BeginMarkedContent { .. }
                    | PdfOperatorVariant::BeginMarkedContentWithProps(_) => {
                        depth = depth.saturating_add(1);
                    }
                    PdfOperatorVariant::EndMarkedContent => depth = depth.saturating_sub(1),
                    _ => {}
                }
                depth == 0
            })
            .unwrap_or_else(|| self.operators.len().saturating_sub(start));
        Some(start..start.saturating_add(len))
    }
}

impl FromPdfObject for ContentStream {
    /// Parses a stream or an array of streams within the active object traversal.
    ///
    /// The streams of an array form one content stream (ISO 32000 §7.8.2) and are parsed
    /// in place, in order: an operation can continue from one stream into the next. They
    /// divide only at token boundaries, so the end of a stream also ends a token, such as
    /// a comment or an unterminated string, and inline-image data ends in its own stream.
    ///
    /// Malformed content syntax is parsed best-effort, retaining recovered operators.
    /// Object resolution and shape errors propagate.
    fn from_pdf_object(context: ObjectContext<'_, impl ObjectAccess + ?Sized>) -> ReadResult<Self> {
        match context.object().kind() {
            ObjectKind::Array => {
                let mut array = context.array()?;
                let mut streams = Vec::with_capacity(array.array().len());
                for (index, element) in array.array().iter().enumerate() {
                    // Null and dangling entries contribute no content (ISO 32000 §7.3.10).
                    if !array.is_absent(element)? {
                        streams.push(array.at::<StreamObject>(index)?);
                    }
                }
                let segments: Vec<&[u8]> = streams.iter().map(StreamObject::raw_data).collect();
                Ok(Self {
                    operators: parse_operators(&Segments::new(&segments)),
                })
            }
            _ => Ok(Self::parse(context.stream()?.stream().raw_data())),
        }
    }
}

/// Parses the operators of a content stream written across `segments`, best-effort,
/// preserving operators recovered around malformed syntax.
fn parse_operators(segments: &Segments<'_>) -> Vec<PdfOperatorVariant> {
    let reader = ObjectReader::new(EmptySource);
    let mut session = reader.session();
    let mut operators = Vec::new();
    let mut parser =
        OperatorStreamParser::new(PdfParser::from(segments), &mut session, &mut operators);
    while parser.parse_next_item() {}
    operators
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use pdf_content_stream_operators::{
        PdfTextItem,
        variants::PdfOperatorVariant::{self, *},
    };
    use pdf_object_reader::{
        EmptySource, dictionary::Dictionary, object_variant::ObjectVariant, stream::StreamObject,
    };

    use super::ContentStream;

    struct PageContents(Option<ContentStream>);

    impl pdf_object_reader::FromPdfObject for PageContents {
        fn from_pdf_object(
            context: pdf_object_reader::ObjectContext<
                '_,
                impl pdf_object_reader::ObjectAccess + ?Sized,
            >,
        ) -> pdf_object_reader::ReadResult<Self> {
            Ok(Self(context.dictionary()?.optional(b"Contents")?))
        }
    }

    fn stream_object(object_number: u32, data: &[u8]) -> StreamObject {
        StreamObject::new(object_number, 0, Dictionary::default(), data.to_vec())
    }

    struct MapResolver {
        objects: BTreeMap<u32, ObjectVariant>,
    }

    impl pdf_object_reader::ObjectSource for MapResolver {
        type Error = std::convert::Infallible;

        fn read_object(
            &self,
            id: pdf_object_reader::object_id::ObjectId,
        ) -> Result<Option<pdf_object_reader::pdf_object::PdfObject>, Self::Error> {
            Ok(self
                .objects
                .get(&id.number)
                .cloned()
                .map(pdf_object_reader::pdf_object::PdfObject::new))
        }
    }

    #[test]
    fn content_stream_read_returns_expected_operators() {
        let reader = pdf_object_reader::ObjectReader::new(EmptySource);
        let parsed = reader
            .read::<ContentStream>(&ObjectVariant::Stream(stream_object(
                1,
                b"BX EX 10 20 m 30 40 l",
            )))
            .expect("stream should parse");

        assert!(matches!(
            parsed.operators.as_slice(),
            [
                BeginCompatibility,
                EndCompatibility,
                MoveTo { x: 10.0, y: 20.0 },
                LineTo { x: 30.0, y: 40.0 }
            ]
        ));
    }

    #[test]
    fn content_stream_read_handles_bare_sign_text_array_adjustment() {
        let reader = pdf_object_reader::ObjectReader::new(EmptySource);
        let parsed = reader.read::<ContentStream>(
            &ObjectVariant::Stream(stream_object(
                1,
                b"BT\n/F1 11.67 Tf\n1 0 0 1 10 20 Tm\n[(e)-4(x)12(t)-3(e)-4(n)-4(s)3(i)3(v)-(e)-4(l)3(y)]TJ\nET\n",
            )),
        )
        .expect("stream should parse");

        assert!(matches!(
            parsed.operators.get(3),
            Some(PdfOperatorVariant::ShowTextArray { elements })
                if elements
                    == &vec![
                        PdfTextItem::Text(b"e".into()),
                        PdfTextItem::Adjustment(-4.0),
                        PdfTextItem::Text(b"x".into()),
                        PdfTextItem::Adjustment(12.0),
                        PdfTextItem::Text(b"t".into()),
                        PdfTextItem::Adjustment(-3.0),
                        PdfTextItem::Text(b"e".into()),
                        PdfTextItem::Adjustment(-4.0),
                        PdfTextItem::Text(b"n".into()),
                        PdfTextItem::Adjustment(-4.0),
                        PdfTextItem::Text(b"s".into()),
                        PdfTextItem::Adjustment(3.0),
                        PdfTextItem::Text(b"i".into()),
                        PdfTextItem::Adjustment(3.0),
                        PdfTextItem::Text(b"v".into()),
                        PdfTextItem::Adjustment(0.0),
                        PdfTextItem::Text(b"e".into()),
                        PdfTextItem::Adjustment(-4.0),
                        PdfTextItem::Text(b"l".into()),
                        PdfTextItem::Adjustment(3.0),
                        PdfTextItem::Text(b"y".into()),
                    ]
        ));
    }

    #[test]
    fn content_stream_read_parses_inline_image() {
        let reader = pdf_object_reader::ObjectReader::new(EmptySource);
        let parsed = reader
            .read::<ContentStream>(&ObjectVariant::Stream(stream_object(
                1,
                b"BI /W 1 /H 1 /BPC 8 /CS /G ID \x00 EI",
            )))
            .expect("inline image should parse");

        assert!(matches!(parsed.operators.as_slice(), [InlineImage(_)]));
    }

    #[test]
    fn content_stream_read_skips_unknown_operator_and_recovers() {
        let reader = pdf_object_reader::ObjectReader::new(EmptySource);
        let parsed = reader
            .read::<ContentStream>(&ObjectVariant::Stream(stream_object(1, b"@ q")))
            .expect("stream should parse");

        assert!(matches!(parsed.operators.as_slice(), [SaveGraphicsState]));
    }

    #[test]
    fn content_stream_read_parses_array_streams_as_one_stream() {
        let contents = ObjectVariant::Array(
            vec![
                ObjectVariant::Reference(pdf_object_reader::object_id::ObjectId::new(1, 0)),
                ObjectVariant::Reference(pdf_object_reader::object_id::ObjectId::new(2, 0)),
            ]
            .into(),
        );
        let resolver = MapResolver {
            objects: BTreeMap::from([
                (1, ObjectVariant::Stream(stream_object(1, b"1 2"))),
                (2, ObjectVariant::Stream(stream_object(2, b"m"))),
            ]),
        };
        let reader = pdf_object_reader::ObjectReader::new(&resolver);

        let parsed = reader
            .read::<ContentStream>(&contents)
            .expect("contents array should parse");

        assert!(matches!(
            parsed.operators.as_slice(),
            [MoveTo { x: 1.0, y: 2.0 }]
        ));
    }

    #[test]
    fn content_stream_read_rejects_non_stream_array_entries() {
        let contents = ObjectVariant::Array(vec![ObjectVariant::Integer(0)].into());
        let reader = pdf_object_reader::ObjectReader::new(EmptySource);

        let err = reader
            .read::<ContentStream>(&contents)
            .err()
            .expect("non-stream array entries should fail");

        assert!(matches!(
        err,
        pdf_object_reader::ObjectReadError::At {
            location: pdf_object_reader::ReadLocation::ArrayIndex(0),
            source,
        } if matches!(*source, pdf_object_reader::ObjectReadError::TypeMismatch {
            expected: pdf_object_reader::object_kind::ObjectKind::Stream,
            actual: pdf_object_reader::object_kind::ObjectKind::Integer,
        })));
    }

    #[test]
    fn content_stream_read_skips_malformed_inline_image() {
        let reader = pdf_object_reader::ObjectReader::new(EmptySource);
        let parsed = reader
            .read::<ContentStream>(&ObjectVariant::Stream(stream_object(
                1,
                b"BI /W 1 /H 1 ID abc Q",
            )))
            .expect("malformed inline image should be skipped");

        assert!(matches!(
            parsed.operators.as_slice(),
            [RestoreGraphicsState]
        ));
    }

    #[test]
    fn optional_contents_is_absent_for_missing_contents() {
        let page = Dictionary::default();
        let reader = pdf_object_reader::ObjectReader::new(EmptySource);

        let contents = reader
            .read::<PageContents>(&ObjectVariant::Dictionary(page))
            .expect("missing contents should not error")
            .0;

        assert!(contents.is_none());
    }

    #[test]
    fn optional_contents_parses_stream_arrays() {
        let contents = ObjectVariant::Array(
            vec![
                ObjectVariant::Reference(pdf_object_reader::object_id::ObjectId::new(1, 0)),
                ObjectVariant::Reference(pdf_object_reader::object_id::ObjectId::new(2, 0)),
            ]
            .into(),
        );
        let page = Dictionary::from_iter(BTreeMap::from([(Vec::from(b"Contents"), contents)]));
        let resolver = MapResolver {
            objects: BTreeMap::from([
                (1, ObjectVariant::Stream(stream_object(1, b"q"))),
                (2, ObjectVariant::Stream(stream_object(2, b"Q"))),
            ]),
        };
        let reader = pdf_object_reader::ObjectReader::new(&resolver);

        let content_stream = reader
            .read::<PageContents>(&ObjectVariant::Dictionary(page))
            .expect("contents array should parse")
            .0
            .expect("page should have a content stream");

        assert!(matches!(
            content_stream.operators.as_slice(),
            [SaveGraphicsState, RestoreGraphicsState]
        ));
    }

    #[test]
    fn content_stream_is_plain_data_after_parsing() {
        let content_stream = ContentStream {
            operators: vec![PdfOperatorVariant::SaveGraphicsState],
        };

        assert_eq!(content_stream.operators.len(), 1);
    }
}
