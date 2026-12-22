use crate::text_encoding::Utf16BeUnits;
use thiserror::Error;

const UTF16_BIG_ENDIAN_BOM: &[u8] = &[0xFE, 0xFF];
const UTF8_BOM: &[u8] = &[0xEF, 0xBB, 0xBF];

/// Errors produced while decoding a PDF text string.
#[derive(Clone, Debug, Error, Eq, PartialEq)]
pub enum TextStringError {
    /// A UTF-16BE string ends with an incomplete code unit.
    #[error("UTF-16BE PDF text string has an incomplete trailing code unit")]
    IncompleteUtf16CodeUnit,
    /// A UTF-16BE string contains an invalid surrogate sequence.
    #[error("PDF text string contains invalid UTF-16BE")]
    InvalidUtf16,
    /// A BOM-marked UTF-8 string contains invalid UTF-8.
    #[error("PDF text string contains invalid UTF-8")]
    InvalidUtf8,
    /// Retained for compatibility. [`decode`] replaces undefined PDFDocEncoding bytes.
    #[error("byte 0x{byte:02X} is undefined in PDFDocEncoding")]
    UndefinedPdfDocEncodingByte { byte: u8 },
}

/// Decodes a PDF text string into Unicode.
///
/// UTF-16BE and UTF-8 strings are identified by their required byte-order
/// marks. An unmarked string is decoded using PDFDocEncoding, with one
/// replacement character (U+FFFD) per undefined byte.
pub fn decode(bytes: &[u8]) -> Result<String, TextStringError> {
    if let Some(body) = bytes.strip_prefix(UTF16_BIG_ENDIAN_BOM) {
        return decode_utf16_big_endian(body);
    }
    if let Some(body) = bytes.strip_prefix(UTF8_BOM) {
        return std::str::from_utf8(body)
            .map(str::to_owned)
            .map_err(|_| TextStringError::InvalidUtf8);
    }

    Ok(bytes.iter().copied().map(decode_pdf_doc_byte).collect())
}

/// Encodes Unicode text into a PDF text string.
///
/// Uses PDFDocEncoding when every character is representable and the resulting
/// bytes would not be mistaken for a UTF-16BE or UTF-8 BOM. Otherwise encodes
/// the text as UTF-16BE prefixed with the required `[0xFE, 0xFF]` BOM.
pub fn encode(text: &str) -> Vec<u8> {
    if let Some(bytes) = encode_pdf_doc(text)
        && !bytes.starts_with(UTF16_BIG_ENDIAN_BOM)
        && !bytes.starts_with(UTF8_BOM)
    {
        return bytes;
    }

    encode_utf16_big_endian(text)
}

fn encode_pdf_doc(text: &str) -> Option<Vec<u8>> {
    let mut bytes = Vec::with_capacity(text.len());
    for character in text.chars() {
        bytes.push(encode_pdf_doc_char(character)?);
    }
    Some(bytes)
}

fn encode_pdf_doc_char(character: char) -> Option<u8> {
    if let Ok(byte) = u8::try_from(u32::from(character)) {
        return match byte {
            b'\t' | b'\n' | b'\r' | 0x20..=0x7E | 0xA1..=0xAC | 0xAE..=0xFF => Some(byte),
            _ => None,
        };
    }
    if character == '\u{20AC}' {
        return Some(0xA0);
    }
    if let Some(offset) = PDF_DOC_DIACRITICS.iter().position(|&c| c == character) {
        return u8::try_from(offset)
            .ok()
            .and_then(|offset| 0x18_u8.checked_add(offset));
    }
    if let Some(offset) = PDF_DOC_PUNCTUATION.iter().position(|&c| c == character) {
        return u8::try_from(offset)
            .ok()
            .and_then(|offset| 0x80_u8.checked_add(offset));
    }
    None
}

fn encode_utf16_big_endian(text: &str) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(
        text.len()
            .saturating_mul(2)
            .saturating_add(UTF16_BIG_ENDIAN_BOM.len()),
    );
    bytes.extend_from_slice(UTF16_BIG_ENDIAN_BOM);
    for unit in text.encode_utf16() {
        bytes.extend_from_slice(&unit.to_be_bytes());
    }
    bytes
}

fn decode_utf16_big_endian(bytes: &[u8]) -> Result<String, TextStringError> {
    let units = Utf16BeUnits::from(bytes);
    if units.trailing_byte().is_some() {
        return Err(TextStringError::IncompleteUtf16CodeUnit);
    }

    units
        .chars()
        .collect::<Result<String, _>>()
        .map_err(|_| TextStringError::InvalidUtf16)
}

fn decode_pdf_doc_byte(byte: u8) -> char {
    let character = match byte {
        0x18..=0x1F => byte
            .checked_sub(0x18)
            .and_then(|offset| PDF_DOC_DIACRITICS.get(usize::from(offset))),
        0x80..=0x9E => byte
            .checked_sub(0x80)
            .and_then(|offset| PDF_DOC_PUNCTUATION.get(usize::from(offset))),
        0xA0 => Some(&'\u{20AC}'),
        // PDF Reference, Table D.2 marks these codes as undefined.
        0x00..=0x08 | 0x0B..=0x0C | 0x0E..=0x17 | 0x7F | 0x9F | 0xAD => None,
        _ => return char::from(byte),
    };
    character.copied().unwrap_or(char::REPLACEMENT_CHARACTER)
}

/// PDFDocEncoding characters for bytes 0x18 through 0x1F.
const PDF_DOC_DIACRITICS: [char; 8] = [
    '\u{02D8}', '\u{02C7}', '\u{02C6}', '\u{02D9}', '\u{02DD}', '\u{02DB}', '\u{02DA}', '\u{02DC}',
];

/// PDFDocEncoding characters for bytes 0x80 through 0x9E.
const PDF_DOC_PUNCTUATION: [char; 31] = [
    '\u{2022}', '\u{2020}', '\u{2021}', '\u{2026}', '\u{2014}', '\u{2013}', '\u{0192}', '\u{2044}',
    '\u{2039}', '\u{203A}', '\u{2212}', '\u{2030}', '\u{201E}', '\u{201C}', '\u{201D}', '\u{2018}',
    '\u{2019}', '\u{201A}', '\u{2122}', '\u{FB01}', '\u{FB02}', '\u{0141}', '\u{0152}', '\u{0160}',
    '\u{0178}', '\u{017D}', '\u{0131}', '\u{0142}', '\u{0153}', '\u{0161}', '\u{017E}',
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_utf16_big_endian_bmp_and_supplementary_characters() {
        let bytes = [
            0xFE, 0xFF, 0x00, 0x63, 0x00, 0x61, 0x00, 0x66, 0x00, 0xE9, 0x00, 0x20, 0xD8, 0x3D,
            0xDE, 0x42,
        ];
        assert_eq!(decode(&bytes), Ok("caf\u{e9} \u{1f642}".to_owned()));
    }

    #[test]
    fn rejects_incomplete_and_invalid_utf16() {
        assert_eq!(
            decode(&[0xFE, 0xFF, 0x00]),
            Err(TextStringError::IncompleteUtf16CodeUnit)
        );
        assert_eq!(
            decode(&[0xFE, 0xFF, 0xD8, 0x3D]),
            Err(TextStringError::InvalidUtf16)
        );
    }

    #[test]
    fn decodes_bom_marked_utf8() {
        assert_eq!(
            decode(&[0xEF, 0xBB, 0xBF, 0xE2, 0x82, 0xAC]),
            Ok("\u{20AC}".to_owned())
        );
        assert_eq!(
            decode(&[0xEF, 0xBB, 0xBF, 0xFF]),
            Err(TextStringError::InvalidUtf8)
        );
    }

    #[test]
    fn decodes_pdf_doc_encoding() {
        assert_eq!(
            decode(&[b'A', 0x80, 0x8D, 0xA0, 0xE9]),
            Ok("A\u{2022}\u{201C}\u{20AC}\u{E9}".to_owned())
        );
    }

    #[test]
    fn unmarked_utf8_is_pdf_doc_encoding() {
        assert_eq!(decode(&[0xC3, 0xA9]), Ok("\u{C3}\u{A9}".to_owned()));
    }

    #[test]
    fn replaces_undefined_pdf_doc_bytes_without_losing_surrounding_text() {
        for byte in [0x7F, 0x9F, 0xAD].into_iter().chain(0x00..=0x17) {
            if matches!(byte, b'\t' | b'\n' | b'\r') {
                continue;
            }
            assert_eq!(
                decode(&[b'A', byte, b'B']),
                Ok("A\u{FFFD}B".to_owned()),
                "byte 0x{byte:02X}"
            );
        }
    }

    #[test]
    fn keeps_pdf_doc_whitespace_and_adjacent_defined_bytes() {
        assert_eq!(
            decode(b"\t\n\r\x18~\x80\x9E\xA0\xAC\xAE"),
            Ok("\t\n\r\u{02D8}~\u{2022}\u{017E}\u{20AC}\u{AC}\u{AE}".to_owned())
        );
    }

    #[test]
    fn encodes_ascii_and_empty_as_pdf_doc_encoding() {
        assert_eq!(encode(""), b"");
        assert_eq!(decode(&encode("")), Ok(String::new()));

        let ascii = "Hello, PDF 1.7!\t\n\r";
        let encoded = encode(ascii);
        assert_eq!(encoded, ascii.as_bytes());
        assert_eq!(decode(&encoded), Ok(ascii.to_owned()));
    }

    #[test]
    fn encodes_pdf_doc_special_characters_without_bom() {
        let text =
            "caf\u{E9} \u{20AC}10 \u{2013} \u{2014} \u{2022} \u{201C}hi\u{201D} \u{02D8}\u{017E}";
        let encoded = encode(text);
        assert!(!encoded.starts_with(UTF16_BIG_ENDIAN_BOM));
        assert_eq!(decode(&encoded), Ok(text.to_owned()));
    }

    #[test]
    fn round_trips_every_defined_pdf_doc_byte() {
        for byte in 0_u8..=u8::MAX {
            let decoded = decode(&[byte]).expect("single byte should decode");
            if decoded == "\u{FFFD}" {
                continue;
            }
            let encoded = encode(&decoded);
            assert_eq!(encoded, vec![byte], "byte 0x{byte:02X} ({decoded:?})");
            assert_eq!(decode(&encoded), Ok(decoded));
        }
    }

    #[test]
    fn encodes_bom_prefixed_pdf_doc_text_as_utf16be() {
        for tricky in ["\u{FE}\u{FF}", "\u{FE}\u{FF}abc", "\u{EF}\u{BB}\u{BF}xyz"] {
            let encoded = encode(tricky);
            assert!(encoded.starts_with(UTF16_BIG_ENDIAN_BOM));
            assert_eq!(decode(&encoded), Ok(tricky.to_owned()));
        }
    }

    #[test]
    fn encodes_non_pdf_doc_unicode_as_utf16be_and_round_trips() {
        for text in [
            "Привет, мир!",
            "日本語テスト",
            "caf\u{E9} \u{1F642}\u{1F680}",
            "non-breaking\u{00A0}space",
            "soft\u{00AD}hyphen",
        ] {
            let encoded = encode(text);
            assert!(encoded.starts_with(UTF16_BIG_ENDIAN_BOM));
            assert_eq!(decode(&encoded), Ok(text.to_owned()));
        }
    }
}
