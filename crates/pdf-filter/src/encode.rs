//! PDF stream filter encoding.

use std::io::Write;

use flate2::{Compression, write::ZlibEncoder};

use crate::error::FilterError;

/// Compression effort for [`encode_flate`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CompressionLevel {
    /// Prioritize encoding speed over output size.
    Fast,
    /// Balanced speed and compression ratio.
    #[default]
    Default,
    /// Prioritize smaller output over encoding speed.
    Best,
}

impl From<CompressionLevel> for Compression {
    fn from(level: CompressionLevel) -> Self {
        match level {
            CompressionLevel::Fast => Self::fast(),
            CompressionLevel::Default => Self::default(),
            CompressionLevel::Best => Self::best(),
        }
    }
}

/// Compresses `data` using the PDF `FlateDecode` (zlib / RFC 1950) format.
///
/// # Errors
///
/// Returns [`FilterError::Compression`] if the zlib encoder fails.
pub fn encode_flate(data: &[u8], level: CompressionLevel) -> Result<Vec<u8>, FilterError> {
    let mut encoder = ZlibEncoder::new(Vec::new(), level.into());
    encoder
        .write_all(data)
        .map_err(|err| FilterError::Compression(err.to_string()))?;
    encoder
        .finish()
        .map_err(|err| FilterError::Compression(err.to_string()))
}

/// Encodes `data` using the PDF `ASCIIHexDecode` format, terminated with `>`.
pub fn encode_ascii_hex(data: &[u8]) -> Vec<u8> {
    let mut output = Vec::with_capacity(data.len().saturating_mul(2).saturating_add(1));
    for &byte in data {
        output.push(nibble_to_upper_hex(byte >> 4));
        output.push(nibble_to_upper_hex(byte & 0x0F));
    }
    output.push(b'>');
    output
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
mod tests {
    use crate::{asciihex::decode_ascii_hex, filter::Filter};

    use super::*;

    #[test]
    fn encode_flate_round_trips_across_payloads_and_levels() {
        let repetitive = b"BT /F1 12 Tf (Hello, Safe-PDF!) Tj ET\n".repeat(64);
        let binary: Vec<u8> = (0_u8..=u8::MAX).collect();
        let payloads: [&[u8]; 4] = [b"", b"hello", &repetitive, &binary];

        for level in [
            CompressionLevel::Fast,
            CompressionLevel::Default,
            CompressionLevel::Best,
        ] {
            for payload in payloads {
                let encoded = encode_flate(payload, level).expect("flate encode should succeed");
                let decoded = Filter::decode_flate(&encoded).expect("flate decode should succeed");
                assert_eq!(decoded, payload);
            }
        }
    }

    #[test]
    fn encode_flate_compresses_repetitive_input() {
        let repetitive = b"0 0 612 792 re f\n".repeat(128);
        let encoded =
            encode_flate(&repetitive, CompressionLevel::Default).expect("flate encode failed");
        assert!(encoded.len() < repetitive.len());
    }

    #[test]
    fn encode_ascii_hex_round_trips_and_terminates_with_eod() {
        let binary: Vec<u8> = (0_u8..=u8::MAX).collect();
        for payload in [b"".as_slice(), b"Hello", &[0x00, 0x0F, 0xA5, 0xFF], &binary] {
            let encoded = encode_ascii_hex(payload);
            assert_eq!(encoded.last(), Some(&b'>'));
            assert_eq!(
                encoded.len(),
                payload.len().saturating_mul(2).saturating_add(1)
            );
            assert_eq!(decode_ascii_hex(&encoded), payload);
        }

        assert_eq!(encode_ascii_hex(b"Hello"), b"48656C6C6F>");
    }
}
