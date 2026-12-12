use pdf_object_reader::version::Version;
use thiserror::Error;

use crate::{error::ParserError, parser::PdfParser};

#[derive(Debug, PartialEq, Error)]
pub enum HeaderError {
    #[error("Invalid PDF header prefix: expected '%PDF-', found '{0}'")]
    InvalidPrefix(String),
    #[error("Invalid version format in PDF header: expected 'major.minor', found '{0}'")]
    InvalidVersionFormat(String),
    #[error("Failed to parse major version number '{0}': {1}")]
    InvalidMajorVersion(String, #[source] std::num::ParseIntError),
    #[error("Failed to parse minor version number '{0}': {1}")]
    InvalidMinorVersion(String, #[source] std::num::ParseIntError),
}

impl PdfParser<'_> {
    /// Parses the PDF file header from the current position in the input stream.
    ///
    /// The header is written as a comment line, so it is read as raw bytes rather than
    /// tokens.
    ///
    /// # Returns
    ///
    /// A `Version` object containing the parsed major and minor version numbers,
    /// or a `ParserError` if the header is malformed.
    pub fn parse_header(&mut self) -> Result<Version, ParserError> {
        const PDF_HEADER: &[u8] = b"%PDF-";

        // Read up to the EOL, but don't consume EOL yet.
        let line_bytes = self.lexer.read_while(|b| b != b'\n' && b != b'\r');
        let version_bytes = line_bytes.strip_prefix(PDF_HEADER).ok_or_else(|| {
            HeaderError::InvalidPrefix(String::from_utf8_lossy(line_bytes).into_owned())
        })?;
        let version_str = String::from_utf8_lossy(version_bytes);

        // Split the version number into major and minor parts.
        let vs: &str = version_str.as_ref();
        let (major_str, minor_str) = vs
            .split_once('.')
            .ok_or_else(|| HeaderError::InvalidVersionFormat(vs.to_string()))?;

        let major = major_str
            .parse::<u8>()
            .map_err(|e| HeaderError::InvalidMajorVersion(major_str.to_string(), e))?;

        let minor = minor_str
            .parse::<u8>()
            .map_err(|e| HeaderError::InvalidMinorVersion(minor_str.to_string(), e))?;

        self.lexer.read_line_end();

        Ok(Version::new(major, minor))
    }

    /// Searches the opening bytes of the file for a `%PDF-` header and parses it when found.
    ///
    /// ISO 32000 permits the PDF header to appear somewhere within the first 1024 bytes.
    /// This helper restores the parser position before returning so callers can probe for a
    /// header without affecting later random-access parsing.
    pub fn parse_header_in_opening_bytes(&mut self) -> Result<Option<Version>, ParserError> {
        const HEADER_SEARCH_LIMIT: usize = 1024;
        const PDF_HEADER_PREFIX: &[u8] = b"%PDF-";

        let mark = self.position();
        let input = self.input();
        let search_len = input.len().min(HEADER_SEARCH_LIMIT);
        let opening_bytes = input.get(..search_len).unwrap_or(&[]);
        let header_position = opening_bytes
            .windows(PDF_HEADER_PREFIX.len())
            .position(|window| window == PDF_HEADER_PREFIX);

        let version = match header_position {
            Some(position) => {
                self.lexer.seek(position);
                match self.parse_header() {
                    Ok(version) => Some(version),
                    Err(ParserError::HeaderError(_)) => None,
                    Err(err) => {
                        self.lexer.seek(mark);
                        return Err(err);
                    }
                }
            }
            None => None,
        };

        self.lexer.seek(mark);
        Ok(version)
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_header_valid() {
        let input = b"%PDF-1.7\n";
        let mut parser = PdfParser::from(input.as_slice());
        let version = parser.parse_header();
        let version = version.unwrap();
        assert_eq!(version.major(), 1);
        assert_eq!(version.minor(), 7);
    }

    #[test]
    fn test_parse_header_invalid_format() {
        let input = b"%PDF-1.x";
        let mut parser = PdfParser::from(input.as_slice());
        let result = parser.parse_header();
        assert!(result.is_err());
    }

    #[test]
    fn test_parse_header_in_opening_bytes_valid() {
        let input = b"%PDF-1.7\n";
        let mut parser = PdfParser::from(input.as_slice());
        let version = parser.parse_header_in_opening_bytes().unwrap();
        let version = version.unwrap();
        assert_eq!(version.major(), 1);
        assert_eq!(version.minor(), 7);
        assert_eq!(parser.position(), 0);
    }

    #[test]
    fn test_parse_header_in_opening_bytes_with_leading_junk() {
        let input = b"garbage before header\n%PDF-1.4\n";
        let mut parser = PdfParser::from(input.as_slice());
        let version = parser.parse_header_in_opening_bytes().unwrap();
        let version = version.unwrap();
        assert_eq!(version.major(), 1);
        assert_eq!(version.minor(), 4);
        assert_eq!(parser.position(), 0);
    }

    #[test]
    fn test_parse_header_in_opening_bytes_missing_header() {
        let input = b"%\xe2\xe3\xcf\xd3\n1 0 obj\n";
        let mut parser = PdfParser::from(input.as_slice());
        let version = parser.parse_header_in_opening_bytes().unwrap();
        assert!(version.is_none());
        assert_eq!(parser.position(), 0);
    }

    #[test]
    fn test_parse_header_in_opening_bytes_malformed_header_returns_none() {
        let input = b"%PDF-1.\n1 0 obj\n";
        let mut parser = PdfParser::from(input.as_slice());
        let version = parser.parse_header_in_opening_bytes().unwrap();
        assert!(version.is_none());
        assert_eq!(parser.position(), 0);
    }
}
