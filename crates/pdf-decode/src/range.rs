//! Decode ranges used to map normalized sample values into output values.

use num_traits::ToPrimitive;

use crate::error::DecodeError;

/// Represents a `/Decode` range for a single PDF sample component.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DecodeRange {
    min: f32,
    max: f32,
}

impl DecodeRange {
    /// Creates a new decode range from finite minimum and maximum values.
    pub fn new(min: f32, max: f32) -> Result<Self, DecodeError> {
        if !min.is_finite() || !max.is_finite() {
            return Err(DecodeError::InvalidDecodeValue);
        }

        Ok(Self { min, max })
    }

    /// Returns the minimum and maximum values.
    pub fn bounds(&self) -> [f32; 2] {
        [self.min, self.max]
    }

    /// Returns the identity decode range.
    pub fn identity() -> Self {
        Self { min: 0.0, max: 1.0 }
    }

    /// Returns the range whose every value is one minus this range's value for the
    /// same sample.
    pub fn complement(&self) -> Self {
        Self {
            min: 1.0 - self.min,
            max: 1.0 - self.max,
        }
    }

    /// Maps one packed sample byte into the requested output range.
    pub fn map_byte(&self, sample: u8, sample_max: u8, output_max: u8) -> u8 {
        let decoded = self.map_f32(sample, sample_max);
        let scaled = decoded * f32::from(output_max);
        let clamped = scaled.clamp(0.0, f32::from(output_max));
        clamped.round().to_u8().unwrap_or(u8::MAX)
    }

    /// Returns `map_byte` of every possible sample byte, indexed by the sample.
    pub fn byte_table(&self, sample_max: u8, output_max: u8) -> [u8; 256] {
        std::array::from_fn(|sample| {
            u8::try_from(sample).map_or(u8::MAX, |sample| {
                self.map_byte(sample, sample_max, output_max)
            })
        })
    }

    /// Maps one packed sample byte to a palette index.
    ///
    /// An Indexed image's range is already in index units (its default is
    /// `[0 2^bpc-1]`), so the decoded value is rounded rather than scaled.
    pub fn map_index(&self, sample: u8, sample_max: u8) -> u8 {
        self.map_f32(sample, sample_max)
            .round()
            .clamp(0.0, f32::from(u8::MAX))
            .to_u8()
            .unwrap_or(u8::MAX)
    }

    /// Maps one packed sample byte into this range without quantizing the result.
    pub fn map_f32(&self, sample: u8, sample_max: u8) -> f32 {
        let sample_max = f32::from(sample_max.max(1));
        let normalized = f32::from(sample) / sample_max;
        self.min + normalized * (self.max - self.min)
    }

    /// Maps a packed `bits`-wide sample code into this range.
    ///
    /// Code `0` maps onto the minimum and the largest `bits`-wide code onto the maximum.
    pub fn map_code(&self, code: u32, bits: u8) -> Result<f32, DecodeError> {
        let code_max = u32::MAX
            .checked_shr(u32::from(32_u8.saturating_sub(bits)))
            .ok_or_else(|| DecodeError::InvalidBitsPerSample {
                bits_per_sample: usize::from(bits),
            })?;
        let code = code.to_f32().ok_or(DecodeError::InvalidSampleData)?;
        let code_max = code_max.to_f32().ok_or(DecodeError::InvalidSampleData)?;
        Ok(self.min + (code / code_max) * (self.max - self.min))
    }
}
