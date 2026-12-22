//! Serialization of PDF objects into canonical PDF syntax (ISO 32000-1 §7.3).

use std::borrow::Cow;
use std::io::Write;

use pdf_filter::encode::{CompressionLevel, encode_flate};
use pdf_object_reader::{
    dictionary::Dictionary, object_id::ObjectId, object_variant::ObjectVariant,
    pdf_array::PdfArray, pdf_string::PdfString, stream::StreamObject, string_kind::StringKind,
};
use pdf_tokenizer::character_class::is_pdf_delimiter;

use crate::counting_writer::CountingWriter;
use crate::error::WriteError;

/// Controls how decoded PDF streams are encoded when serialized.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StreamEncodeOptions {
    /// Whether to compress decoded streams with `FlateDecode`.
    pub compress: bool,
    /// Zlib compression effort used when `compress` is enabled.
    pub compression_level: CompressionLevel,
    /// When `true`, only apply `FlateDecode` if the compressed output is strictly
    /// smaller than the raw stream bytes. When `false`, always apply `FlateDecode`
    /// when `compress` is enabled.
    pub only_if_smaller: bool,
}

impl Default for StreamEncodeOptions {
    fn default() -> Self {
        Self {
            compress: true,
            compression_level: CompressionLevel::Default,
            only_if_smaller: true,
        }
    }
}

/// Serializes any value [`ObjectVariant`] into `writer`.
///
/// Rejects non-value variants (`Trailer`, `CrossReferenceTable`, `EndOfFile`) with
/// [`WriteError::UnsupportedVariant`].
pub fn write_object<W: Write>(
    writer: &mut CountingWriter<W>,
    object: &ObjectVariant,
    stream_opts: StreamEncodeOptions,
) -> Result<(), WriteError> {
    match object {
        ObjectVariant::Null => writer.write_bytes(b"null"),
        ObjectVariant::Boolean(true) => writer.write_bytes(b"true"),
        ObjectVariant::Boolean(false) => writer.write_bytes(b"false"),
        ObjectVariant::Integer(value) => write_integer(writer, *value),
        ObjectVariant::Real(value) => write_real(writer, *value),
        ObjectVariant::String(string) => write_string(writer, string),
        ObjectVariant::Array(array) => write_array(writer, array, stream_opts),
        ObjectVariant::Dictionary(dictionary) => write_dictionary(writer, dictionary, stream_opts),
        ObjectVariant::Reference(id) => write_reference(writer, *id),
        ObjectVariant::Stream(stream) => write_stream_object(writer, stream, stream_opts),
        ObjectVariant::Trailer(_) => Err(WriteError::UnsupportedVariant("Trailer")),
        ObjectVariant::CrossReferenceTable(_) => {
            Err(WriteError::UnsupportedVariant("CrossReferenceTable"))
        }
        ObjectVariant::EndOfFile => Err(WriteError::UnsupportedVariant("EndOfFile")),
    }
}

/// Serializes an indirect object definition (`N G obj\n...\nendobj\n`).
///
/// Rejects object number `0`, which is reserved for the free-list head.
pub fn write_indirect_object<W: Write>(
    writer: &mut CountingWriter<W>,
    id: ObjectId,
    object: &ObjectVariant,
    stream_opts: StreamEncodeOptions,
) -> Result<(), WriteError> {
    if id.number == 0 {
        return Err(WriteError::InvalidObjectId(0));
    }
    let header = format!("{} {} obj\n", id.number, id.generation);
    writer.write_bytes(header.as_bytes())?;
    write_object(writer, object, stream_opts)?;
    writer.write_bytes(b"\nendobj\n")
}

/// Serializes an indirect object reference (`N G R`).
pub fn write_reference<W: Write>(
    writer: &mut CountingWriter<W>,
    id: ObjectId,
) -> Result<(), WriteError> {
    let formatted = format!("{} {} R", id.number, id.generation);
    writer.write_bytes(formatted.as_bytes())
}

/// Serializes a PDF integer in decimal notation.
pub fn write_integer<W: Write>(
    writer: &mut CountingWriter<W>,
    value: i64,
) -> Result<(), WriteError> {
    let formatted = value.to_string();
    writer.write_bytes(formatted.as_bytes())
}

/// Serializes a PDF real number in fixed-point notation without scientific notation.
///
/// Rejects `NaN` and infinite values with [`WriteError::NonFiniteReal`], normalizes
/// `-0.0` to `0`, and trims trailing fractional zeros.
pub fn write_real<W: Write>(writer: &mut CountingWriter<W>, value: f64) -> Result<(), WriteError> {
    if !value.is_finite() {
        return Err(WriteError::NonFiniteReal(value));
    }
    if value == 0.0 {
        return writer.write_bytes(b"0");
    }
    let formatted = value.to_string();
    let trimmed = if formatted.contains('.') {
        formatted.trim_end_matches('0').trim_end_matches('.')
    } else {
        formatted.as_str()
    };
    if trimmed.is_empty() || trimmed == "-" || trimmed == "-0" {
        return writer.write_bytes(b"0");
    }
    writer.write_bytes(trimmed.as_bytes())
}

/// Serializes a PDF name (`/Name`), `#XX`-escaping bytes outside `0x21..=0x7E`,
/// `#` itself, and all PDF delimiters.
pub fn write_name<W: Write>(
    writer: &mut CountingWriter<W>,
    bytes: &[u8],
) -> Result<(), WriteError> {
    writer.write_byte(b'/')?;
    for &byte in bytes {
        if !(0x21..=0x7E).contains(&byte) || byte == b'#' || is_pdf_delimiter(byte) {
            let escaped = [
                b'#',
                nibble_to_upper_hex(byte >> 4),
                nibble_to_upper_hex(byte & 0x0F),
            ];
            writer.write_bytes(&escaped)?;
        } else {
            writer.write_byte(byte)?;
        }
    }
    Ok(())
}

/// Serializes a [`PdfString`] according to its [`StringKind`].
pub fn write_string<W: Write>(
    writer: &mut CountingWriter<W>,
    string: &PdfString,
) -> Result<(), WriteError> {
    match string.kind() {
        StringKind::Name => write_name(writer, string.as_bytes()),
        StringKind::Literal => write_literal_string(writer, string.as_bytes()),
        StringKind::Hexadecimal => write_hex_string(writer, string.as_bytes()),
    }
}

/// Serializes raw bytes as a PDF literal string `(...)` with standard escape sequences
/// and 3-digit octal escapes for non-printable bytes.
pub fn write_literal_string<W: Write>(
    writer: &mut CountingWriter<W>,
    bytes: &[u8],
) -> Result<(), WriteError> {
    writer.write_byte(b'(')?;
    for &byte in bytes {
        match byte {
            b'\\' => writer.write_bytes(b"\\\\")?,
            b'(' => writer.write_bytes(b"\\(")?,
            b')' => writer.write_bytes(b"\\)")?,
            b'\n' => writer.write_bytes(b"\\n")?,
            b'\r' => writer.write_bytes(b"\\r")?,
            b'\t' => writer.write_bytes(b"\\t")?,
            0x08 => writer.write_bytes(b"\\b")?,
            0x0C => writer.write_bytes(b"\\f")?,
            0x20..=0x7E => writer.write_byte(byte)?,
            other => {
                let octal = [
                    b'\\',
                    b'0'.wrapping_add((other >> 6) & 0x07),
                    b'0'.wrapping_add((other >> 3) & 0x07),
                    b'0'.wrapping_add(other & 0x07),
                ];
                writer.write_bytes(&octal)?;
            }
        }
    }
    writer.write_byte(b')')
}

/// Serializes raw bytes as a PDF hexadecimal string `<AABB...>`.
pub fn write_hex_string<W: Write>(
    writer: &mut CountingWriter<W>,
    bytes: &[u8],
) -> Result<(), WriteError> {
    writer.write_byte(b'<')?;
    for &byte in bytes {
        let pair = [
            nibble_to_upper_hex(byte >> 4),
            nibble_to_upper_hex(byte & 0x0F),
        ];
        writer.write_bytes(&pair)?;
    }
    writer.write_byte(b'>')
}

/// Serializes a [`PdfArray`] as `[elem1 elem2 ...]`.
pub fn write_array<W: Write>(
    writer: &mut CountingWriter<W>,
    array: &PdfArray,
    stream_opts: StreamEncodeOptions,
) -> Result<(), WriteError> {
    writer.write_byte(b'[')?;
    for (index, item) in array.iter().enumerate() {
        if index > 0 {
            writer.write_byte(b' ')?;
        }
        write_object(writer, item, stream_opts)?;
    }
    writer.write_byte(b']')
}

/// Serializes a [`Dictionary`] as `<< /Key1 val1 /Key2 val2 >>` in sorted key order.
pub fn write_dictionary<W: Write>(
    writer: &mut CountingWriter<W>,
    dictionary: &Dictionary,
    stream_opts: StreamEncodeOptions,
) -> Result<(), WriteError> {
    writer.write_bytes(b"<<")?;
    for (index, (key, value)) in dictionary.iter().enumerate() {
        if index > 0 {
            writer.write_byte(b' ')?;
        }
        write_name(writer, key)?;
        writer.write_byte(b' ')?;
        write_object(writer, value, stream_opts)?;
    }
    writer.write_bytes(b">>")
}

/// Serializes a [`StreamObject`], respecting [`StreamObject::filters_applied`].
///
/// - When `filters_applied()` is `false`, the raw encoded bytes are written verbatim with
///   their existing `/Filter` and `/DecodeParms`, and `/Length` is updated to the exact
///   written byte length.
/// - When `filters_applied()` is `true`, any existing `/Filter` and `/DecodeParms` are
///   stripped from the serialized dictionary copy; if `stream_opts.compress` is enabled
///   (and the compressed bytes are smaller, or `only_if_smaller` is `false`), the bytes
///   are compressed with `FlateDecode` and `/Filter /FlateDecode` is set. `/Length` is
///   always written with the exact payload byte count.
pub fn write_stream_object<W: Write>(
    writer: &mut CountingWriter<W>,
    stream: &StreamObject,
    stream_opts: StreamEncodeOptions,
) -> Result<(), WriteError> {
    let mut dict = stream.dictionary.clone();
    let payload: Cow<'_, [u8]> = if stream.filters_applied() {
        dict.take(b"Filter");
        dict.take(b"DecodeParms");
        let raw = stream.raw_data();
        if stream_opts.compress {
            let compressed = encode_flate(raw, stream_opts.compression_level)?;
            if !stream_opts.only_if_smaller || compressed.len() < raw.len() {
                dict.insert(b"Filter", ObjectVariant::name_from_bytes(b"FlateDecode"));
                Cow::Owned(compressed)
            } else {
                Cow::Borrowed(raw)
            }
        } else {
            Cow::Borrowed(raw)
        }
    } else {
        Cow::Borrowed(stream.raw_data())
    };

    let length = i64::try_from(payload.len())
        .map_err(|_| WriteError::ValueOverflow("stream length exceeds i64::MAX"))?;
    dict.insert(b"Length", ObjectVariant::Integer(length));

    write_dictionary(writer, &dict, stream_opts)?;
    writer.write_bytes(b"\nstream\n")?;
    writer.write_bytes(&payload)?;
    writer.write_bytes(b"\nendstream")
}

/// Converts a 4-bit value (`0..=15`) to its uppercase ASCII hexadecimal digit.
const fn nibble_to_upper_hex(nibble: u8) -> u8 {
    match nibble {
        0..=9 => b'0'.wrapping_add(nibble),
        10..=15 => b'A'.wrapping_add(nibble.wrapping_sub(10)),
        _ => b'0',
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    use pdf_filter::filter::decode as decode_stream;
    use pdf_object_reader::{
        cross_reference_table::CrossReferenceTable, pdf_name::PdfName, trailer::Trailer,
    };
    use pdf_parser::parser::PdfParser;

    fn serialize(obj: &ObjectVariant, opts: StreamEncodeOptions) -> Vec<u8> {
        let mut writer = CountingWriter::new(Vec::new());
        write_object(&mut writer, obj, opts).unwrap();
        writer.into_inner()
    }

    #[test]
    fn serializes_primitives() {
        let opts = StreamEncodeOptions::default();
        assert_eq!(serialize(&ObjectVariant::Null, opts), b"null");
        assert_eq!(serialize(&ObjectVariant::Boolean(true), opts), b"true");
        assert_eq!(serialize(&ObjectVariant::Boolean(false), opts), b"false");
        assert_eq!(serialize(&ObjectVariant::Integer(0), opts), b"0");
        assert_eq!(serialize(&ObjectVariant::Integer(-42), opts), b"-42");
        assert_eq!(
            serialize(&ObjectVariant::Reference(ObjectId::new(12, 3)), opts),
            b"12 3 R"
        );
    }

    #[test]
    fn serializes_reals_without_scientific_notation() {
        let opts = StreamEncodeOptions::default();
        assert_eq!(serialize(&ObjectVariant::Real(0.0), opts), b"0");
        assert_eq!(serialize(&ObjectVariant::Real(-0.0), opts), b"0");
        assert_eq!(serialize(&ObjectVariant::Real(1.0), opts), b"1");
        assert_eq!(serialize(&ObjectVariant::Real(-3.25), opts), b"-3.25");
        assert_eq!(serialize(&ObjectVariant::Real(1e-6), opts), b"0.000001");
        assert_eq!(
            serialize(&ObjectVariant::Real(-1e-9), opts),
            b"-0.000000001"
        );

        let tiny = serialize(&ObjectVariant::Real(1e-12), opts);
        assert!(!tiny.contains(&b'e') && !tiny.contains(&b'E'));

        let mut writer = CountingWriter::new(Vec::new());
        assert!(matches!(
            write_object(&mut writer, &ObjectVariant::Real(f64::NAN), opts),
            Err(WriteError::NonFiniteReal(_))
        ));
        assert!(matches!(
            write_object(&mut writer, &ObjectVariant::Real(f64::INFINITY), opts),
            Err(WriteError::NonFiniteReal(_))
        ));
        assert!(matches!(
            write_object(&mut writer, &ObjectVariant::Real(f64::NEG_INFINITY), opts),
            Err(WriteError::NonFiniteReal(_))
        ));
    }

    #[test]
    fn serializes_and_round_trips_names_with_special_bytes() {
        let opts = StreamEncodeOptions::default();
        let raw = b"A#B (C)/D%E\x00\x7F\xFF";
        let name = ObjectVariant::name_from_bytes(raw);
        let bytes = serialize(&name, opts);
        assert_eq!(bytes, b"/A#23B#20#28C#29#2FD#25E#00#7F#FF");

        let mut parser = PdfParser::from(bytes.as_slice());
        let parsed = parser.parse_object().unwrap();
        assert_eq!(parsed, name);
    }

    #[test]
    fn serializes_and_round_trips_literal_and_hex_strings() {
        let opts = StreamEncodeOptions::default();
        let literal_bytes = b"Hi (there)\\\n\r\t\x08\x0C\x01\x7F\xFF0";
        let literal = PdfString::from(literal_bytes, StringKind::Literal);
        let encoded_lit = serialize(&literal, opts);
        assert_eq!(
            encoded_lit,
            b"(Hi \\(there\\)\\\\\\n\\r\\t\\b\\f\\001\\177\\3770)"
        );

        let mut parser = PdfParser::from(encoded_lit.as_slice());
        let parsed_lit = parser.parse_object().unwrap();
        assert_eq!(parsed_lit, literal);

        let hex_bytes = [0x00_u8, 0x0A, 0xBC, 0xFF];
        let hex = PdfString::from(hex_bytes, StringKind::Hexadecimal);
        let encoded_hex = serialize(&hex, opts);
        assert_eq!(encoded_hex, b"<000ABCFF>");

        let mut hex_parser = PdfParser::from(encoded_hex.as_slice());
        let parsed_hex = hex_parser.parse_object().unwrap();
        assert_eq!(parsed_hex, hex);
    }

    #[test]
    fn serializes_sorted_dictionaries_and_arrays() {
        let opts = StreamEncodeOptions::default();
        let dict = Dictionary::from_entries([
            (b"Zebra".as_slice(), ObjectVariant::Integer(1)),
            (
                b"Alpha".as_slice(),
                ObjectVariant::Array(PdfArray::new(vec![
                    ObjectVariant::Integer(10),
                    ObjectVariant::Boolean(true),
                    ObjectVariant::Null,
                ])),
            ),
        ]);
        let bytes = serialize(&ObjectVariant::Dictionary(dict), opts);
        assert_eq!(bytes, b"<</Alpha [10 true null] /Zebra 1>>");
    }

    #[test]
    fn serializes_stream_with_filters_applied_true_and_flate() {
        let repetitive = b"BT /F1 12 Tf (Hello PDF) Tj ET\n".repeat(32);
        let mut dict = Dictionary::default();
        dict.insert(b"Filter", ObjectVariant::name_from_bytes(b"ASCIIHexDecode"));
        dict.insert(
            b"DecodeParms",
            ObjectVariant::Dictionary(Dictionary::default()),
        );
        dict.insert(b"Length", ObjectVariant::Integer(999_999));

        let stream = StreamObject::new(1, 0, dict, repetitive.clone());
        assert!(stream.filters_applied());

        let bytes = serialize(
            &ObjectVariant::Stream(stream),
            StreamEncodeOptions::default(),
        );
        let as_str = String::from_utf8_lossy(&bytes);
        assert!(as_str.contains("/Filter /FlateDecode"));
        assert!(!as_str.contains("/DecodeParms"));
        assert!(!as_str.contains("ASCIIHexDecode"));

        // Extract the compressed stream body and verify it decodes back to `repetitive`.
        let start = bytes
            .windows(b"\nstream\n".len())
            .position(|w| w == b"\nstream\n")
            .unwrap()
            + b"\nstream\n".len();
        let end = bytes
            .windows(b"\nendstream".len())
            .rposition(|w| w == b"\nendstream")
            .unwrap();
        let compressed = bytes.get(start..end).unwrap();
        assert!(compressed.len() < repetitive.len());
        let flate_dict = Dictionary::from_entries([(
            b"Filter".as_slice(),
            ObjectVariant::name_from_bytes(b"FlateDecode"),
        )]);
        let decoded = decode_stream(StreamObject::new_encoded(
            1,
            0,
            flate_dict,
            compressed.to_vec(),
        ))
        .unwrap();
        assert_eq!(decoded.as_ref(), repetitive.as_slice());
    }

    #[test]
    fn serializes_stream_with_filters_applied_false_verbatim() {
        let raw_encoded = b"48656C6C6F>".to_vec();
        let mut dict = Dictionary::default();
        dict.insert(b"Filter", ObjectVariant::name_from_bytes(b"ASCIIHexDecode"));
        dict.insert(b"Length", ObjectVariant::Integer(0));

        let stream = StreamObject::new_encoded(1, 0, dict, raw_encoded.clone());
        assert!(!stream.filters_applied());

        let bytes = serialize(
            &ObjectVariant::Stream(stream),
            StreamEncodeOptions::default(),
        );
        assert_eq!(
            bytes,
            b"<</Filter /ASCIIHexDecode /Length 11>>\nstream\n48656C6C6F>\nendstream"
        );
    }

    #[test]
    fn skips_compression_when_not_smaller_by_default() {
        let tiny = b"hi".to_vec();
        let stream = StreamObject::new(1, 0, Dictionary::default(), tiny);
        let bytes = serialize(
            &ObjectVariant::Stream(stream.clone()),
            StreamEncodeOptions::default(),
        );
        assert_eq!(bytes, b"<</Length 2>>\nstream\nhi\nendstream");

        let force_opts = StreamEncodeOptions {
            compress: true,
            compression_level: CompressionLevel::Default,
            only_if_smaller: false,
        };
        let forced = serialize(&ObjectVariant::Stream(stream), force_opts);
        let forced_str = String::from_utf8_lossy(&forced);
        assert!(forced_str.contains("/Filter /FlateDecode"));
    }

    #[test]
    fn rejects_non_value_variants_and_zero_object_id() {
        let opts = StreamEncodeOptions::default();
        let mut writer = CountingWriter::new(Vec::new());

        assert!(matches!(
            write_object(
                &mut writer,
                &ObjectVariant::Trailer(Trailer::new(Box::default(), None)),
                opts
            ),
            Err(WriteError::UnsupportedVariant("Trailer"))
        ));
        assert!(matches!(
            write_object(
                &mut writer,
                &ObjectVariant::CrossReferenceTable(CrossReferenceTable::new(
                    std::collections::BTreeMap::new(),
                    Trailer::new(Box::default(), None)
                )),
                opts
            ),
            Err(WriteError::UnsupportedVariant("CrossReferenceTable"))
        ));
        assert!(matches!(
            write_object(&mut writer, &ObjectVariant::EndOfFile, opts),
            Err(WriteError::UnsupportedVariant("EndOfFile"))
        ));
        assert!(matches!(
            write_indirect_object(&mut writer, ObjectId::new(0, 0), &ObjectVariant::Null, opts),
            Err(WriteError::InvalidObjectId(0))
        ));

        // Verify PdfName compatibility with dictionary keys.
        let mut dict = Dictionary::default();
        dict.insert(PdfName::from_bytes(b"Key"), ObjectVariant::Null);
        write_dictionary(&mut writer, &dict, opts).unwrap();
        assert_eq!(writer.into_inner(), b"<</Key null>>");
    }
}
