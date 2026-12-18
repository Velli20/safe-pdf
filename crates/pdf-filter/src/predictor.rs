use std::cell::Cell;

use crate::error::FilterError;
use pdf_object_reader::{FromPdfObject, ObjectAccess, ObjectContext, ReadResult};

/// Parameters for the Predictor post-processing step shared by
/// LZWDecode and FlateDecode (PDF spec §7.4.4.4, Table 10).
#[derive(Debug, Clone)]
pub(crate) struct PredictorParams {
    /// Predictor algorithm (1 = none, 2 = TIFF, 10–15 = PNG).
    pub predictor: u8,
    /// Number of interleaved colour components per sample.
    pub colors: usize,
    /// Bits per colour component.
    pub bits_per_component: usize,
    /// Number of samples per row.
    pub columns: usize,
}

impl Default for PredictorParams {
    fn default() -> Self {
        Self {
            predictor: 1,
            colors: 1,
            bits_per_component: 8,
            columns: 1,
        }
    }
}

/// Reads a `/DecodeParms` dictionary; missing or null keys keep the PDF-specified defaults.
impl FromPdfObject for PredictorParams {
    fn from_pdf_object(context: ObjectContext<'_, impl ObjectAccess + ?Sized>) -> ReadResult<Self> {
        let mut context = context.dictionary()?;
        let defaults = Self::default();
        Ok(Self {
            predictor: context
                .optional(b"Predictor")?
                .unwrap_or(defaults.predictor),
            colors: context.optional(b"Colors")?.unwrap_or(defaults.colors),
            bits_per_component: context
                .optional(b"BitsPerComponent")?
                .unwrap_or(defaults.bits_per_component),
            columns: context.optional(b"Columns")?.unwrap_or(defaults.columns),
        })
    }
}

impl PredictorParams {
    /// Undoes the prediction in `data`, reusing its buffer for the reconstructed bytes.
    ///
    /// Predictor 1 (no prediction) returns the data unchanged.
    ///
    /// # Errors
    ///
    /// Returns [`FilterError::Decompression`] if the predictor, or its sample depth, is
    /// not supported.
    pub fn apply(&self, data: Vec<u8>) -> Result<Vec<u8>, FilterError> {
        match self.predictor {
            1 => Ok(data),
            2 => self.undo_tiff(data),
            10..=15 => Ok(self.undo_png(data)),
            other => Err(FilterError::Decompression(format!(
                "unsupported Predictor value {other}"
            ))),
        }
    }

    /// Number of bits in one pixel.
    fn bits_per_pixel(&self) -> usize {
        self.colors.saturating_mul(self.bits_per_component)
    }

    /// Number of bytes per complete row of sample data (before any filter byte).
    fn row_bytes(&self) -> usize {
        self.columns
            .saturating_mul(self.bits_per_pixel())
            .div_ceil(8)
    }

    /// Distance in bytes between a byte and its left neighbour in the PNG filters: the
    /// bytes per pixel, rounded up, and at least one.
    fn pixel_bytes(&self) -> usize {
        self.bits_per_pixel().div_ceil(8).max(1)
    }

    /// TIFF Predictor 2: each sample is stored as its difference from the same
    /// component of the previous pixel in the row.
    ///
    /// A truncated final row is decoded with the bytes available.
    fn undo_tiff(&self, mut data: Vec<u8>) -> Result<Vec<u8>, FilterError> {
        let row_bytes = self.row_bytes();
        if row_bytes == 0 {
            return Ok(Vec::new());
        }
        let rows = data.chunks_mut(row_bytes);
        match self.bits_per_component {
            1 | 2 | 4 => rows.for_each(|row| self.undo_tiff_packed(row)),
            8 => rows.for_each(|row| PredictedRow::from(row).add_left(self.colors)),
            16 => rows.for_each(|row| self.undo_tiff_wide(row)),
            other => {
                return Err(FilterError::Decompression(format!(
                    "TIFF Predictor 2 does not support {other} bits per component"
                )));
            }
        }
        Ok(data)
    }

    /// Undoes TIFF prediction in a row of big-endian 16-bit samples.
    fn undo_tiff_wide(&self, row: &mut [u8]) {
        let samples = Cell::from_mut(row.as_chunks_mut::<2>().0).as_slice_of_cells();
        let current = samples.get(self.colors..).unwrap_or_default();
        for (sample, left) in current.iter().zip(samples) {
            let sum = u16::from_be_bytes(sample.get()).wrapping_add(u16::from_be_bytes(left.get()));
            sample.set(sum.to_be_bytes());
        }
    }

    /// Undoes TIFF prediction in a row of 1-, 2- or 4-bit samples, most significant
    /// first, leaving the padding bits at the end of the row as they are.
    fn undo_tiff_packed(&self, row: &mut [u8]) {
        let bits = self.bits_per_component;
        let mask = u8::MAX >> 8_usize.saturating_sub(bits);
        for index in self.colors..self.columns.saturating_mul(self.colors) {
            let left = PackedSample::new(index.saturating_sub(self.colors), bits);
            let left = row.get(left.byte).map_or(0, |byte| byte >> left.shift);
            let sample = PackedSample::new(index, bits);
            let Some(byte) = row.get_mut(sample.byte) else {
                return;
            };
            let sum = (*byte >> sample.shift).wrapping_add(left) & mask;
            *byte = (*byte & !(mask << sample.shift)) | (sum << sample.shift);
        }
    }

    /// PNG predictors: each row is prefixed by a tag byte naming its filter.
    ///
    /// The tag, not the `/Predictor` value, selects the filter of a row; a row with an
    /// unknown tag is kept as it is. A truncated final row is decoded with the bytes
    /// available, so short trailing data is not silently dropped.
    fn undo_png(&self, mut data: Vec<u8>) -> Vec<u8> {
        let row_bytes = self.row_bytes();
        let pixel_bytes = self.pixel_bytes();
        // The row above the first one. No row is longer than the data, however wide the
        // parameters claim it to be.
        let zeros = vec![0; row_bytes.min(data.len())];

        // Dropping the tags moves every row towards the start of the buffer, so `written`
        // never passes `read`.
        let mut read = 0_usize;
        let mut written = 0_usize;
        while let Some(&tag) = data.get(read) {
            let start = read.saturating_add(1);
            let end = start.saturating_add(row_bytes).min(data.len());
            data.copy_within(start..end, written);
            read = end;

            let Some((decoded, rest)) = data.split_at_mut_checked(written) else {
                break;
            };
            let above = written
                .checked_sub(row_bytes)
                .and_then(|above| decoded.get(above..))
                .unwrap_or(&zeros);
            let length = end.saturating_sub(start);
            let row = PredictedRow::from(rest.get_mut(..length).unwrap_or_default());
            match tag {
                1 => row.add_left(pixel_bytes),
                2 => row.add_above(above),
                3 => row.add_average(above, pixel_bytes),
                4 => row.add_paeth(above, pixel_bytes),
                _ => {}
            }
            written = written.saturating_add(length);
        }
        data.truncate(written);
        data
    }
}

/// Where a 1-, 2- or 4-bit sample is in its row.
struct PackedSample {
    /// The byte holding the sample.
    byte: usize,
    /// The shift bringing the sample to the low bits of that byte.
    shift: usize,
}

impl PackedSample {
    /// Locates the sample at `index` in a row of `bits`-bit samples.
    fn new(index: usize, bits: usize) -> Self {
        let bit = index.saturating_mul(bits);
        Self {
            byte: bit / 8,
            shift: 8_usize.saturating_sub(bits).saturating_sub(bit % 8),
        }
    }
}

/// One row of differences, reconstructed in place from left to right.
///
/// Cells let a byte be updated while its already reconstructed left neighbour is read
/// from the same row.
struct PredictedRow<'a>(&'a [Cell<u8>]);

impl<'a> From<&'a mut [u8]> for PredictedRow<'a> {
    fn from(row: &'a mut [u8]) -> Self {
        Self(Cell::from_mut(row).as_slice_of_cells())
    }
}

impl PredictedRow<'_> {
    /// Adds to each byte the one `distance` bytes to its left (PNG Sub, 8-bit TIFF).
    fn add_left(&self, distance: usize) {
        let current = self.0.get(distance..).unwrap_or_default();
        for (byte, left) in current.iter().zip(self.0) {
            byte.set(byte.get().wrapping_add(left.get()));
        }
    }

    /// Adds to each byte the one above it (PNG Up).
    fn add_above(&self, above: &[u8]) {
        for (byte, above) in self.0.iter().zip(above) {
            byte.set(byte.get().wrapping_add(*above));
        }
    }

    /// Adds to each byte the average of its left and above neighbours (PNG Average).
    fn add_average(&self, above: &[u8], distance: usize) {
        // The first pixel has no left neighbour, which counts as zero.
        for (byte, above) in self.0.iter().zip(above).take(distance) {
            byte.set(byte.get().wrapping_add(above / 2));
        }
        let current = self.0.get(distance..).unwrap_or_default();
        let above = above.get(distance..).unwrap_or_default();
        for ((byte, left), above) in current.iter().zip(self.0).zip(above) {
            let average = left.get().midpoint(*above);
            byte.set(byte.get().wrapping_add(average));
        }
    }

    /// Adds to each byte the Paeth prediction from its neighbours (PNG Paeth).
    fn add_paeth(&self, above: &[u8], distance: usize) {
        // With nothing to the left, the byte above is always the closest.
        for (byte, above) in self.0.iter().zip(above).take(distance) {
            byte.set(byte.get().wrapping_add(*above));
        }
        let current = self.0.get(distance..).unwrap_or_default();
        let neighbours = above.get(distance..).unwrap_or_default().iter().zip(above);
        for ((byte, left), (above, upper_left)) in current.iter().zip(self.0).zip(neighbours) {
            let prediction = paeth_predictor(left.get(), *above, *upper_left);
            byte.set(byte.get().wrapping_add(prediction));
        }
    }
}

/// Returns whichever of `left`, `above` and `upper_left` is closest to
/// `left + above - upper_left`, preferring them in that order (PNG spec §9.4).
///
/// The closest one follows from where `3 * upper_left - left - above` lies relative to
/// `left` and `above`. Each prediction depends on the previous one through `left`, so this
/// form, which needs fewer dependent steps than comparing three distances, is faster.
fn paeth_predictor(left: u8, above: u8, upper_left: u8) -> u8 {
    let threshold = i16::from(upper_left)
        .wrapping_mul(3)
        .wrapping_sub(i16::from(above))
        .wrapping_sub(i16::from(left));
    let low = left.min(above);
    let high = left.max(above);
    if threshold <= i16::from(low) {
        high
    } else if threshold >= i16::from(high) {
        low
    } else {
        upper_left
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn default_params_with(
        predictor: u8,
        colors: usize,
        bpc: usize,
        columns: usize,
    ) -> PredictorParams {
        PredictorParams {
            predictor,
            colors,
            bits_per_component: bpc,
            columns,
        }
    }

    // ---- No prediction ----

    #[test]
    fn predictor_none_returns_unchanged() {
        let data = vec![1, 2, 3, 4, 5];
        let params = default_params_with(1, 1, 8, 5);
        let result = params.apply(data.clone()).unwrap();
        assert_eq!(result, data);
    }

    // ---- TIFF Predictor 2 ----

    #[test]
    fn tiff_predictor_single_color() {
        // 1 color, 8 bpc, 4 columns → row_bytes = 4
        // Input differences: [10, 5, 3, 2]
        // Reconstructed:     [10, 15, 18, 20]
        let params = default_params_with(2, 1, 8, 4);
        let data = vec![10, 5, 3, 2];
        let result = params.apply(data).unwrap();
        assert_eq!(result, vec![10, 15, 18, 20]);
    }

    #[test]
    fn tiff_predictor_three_colors() {
        // 3 colors, 8 bpc, 2 columns → row_bytes = 6
        // Row: [R0, G0, B0, dR1, dG1, dB1]
        // R0=10, G0=20, B0=30, dR1=1, dG1=2, dB1=3
        // Reconstructed: [10, 20, 30, 11, 22, 33]
        let params = default_params_with(2, 3, 8, 2);
        let data = vec![10, 20, 30, 1, 2, 3];
        let result = params.apply(data).unwrap();
        assert_eq!(result, vec![10, 20, 30, 11, 22, 33]);
    }

    #[test]
    fn tiff_predictor_multiple_rows() {
        // 1 color, 8 bpc, 3 columns → row_bytes = 3
        // Two rows: [10, 5, 3] [20, 1, 1]
        // Reconstructed: [10, 15, 18] [20, 21, 22]
        let params = default_params_with(2, 1, 8, 3);
        let data = vec![10, 5, 3, 20, 1, 1];
        let result = params.apply(data).unwrap();
        assert_eq!(result, vec![10, 15, 18, 20, 21, 22]);
    }

    // ---- PNG predictors ----

    #[test]
    fn png_none_filter() {
        // Filter 0 (None): raw bytes pass through.
        // 1 color, 8 bpc, 3 columns → row_bytes = 3, stride = 4
        let params = default_params_with(10, 1, 8, 3);
        let data = vec![0, 10, 20, 30]; // filter_byte=0, data=[10,20,30]
        let result = params.apply(data).unwrap();
        assert_eq!(result, vec![10, 20, 30]);
    }

    #[test]
    fn png_sub_filter() {
        // Filter 1 (Sub): each byte is difference from left (bpp=1 for 1 color, 8 bpc).
        // Input: [10, 5, 3]
        // Reconstructed: [10, 15, 18]
        let params = default_params_with(11, 1, 8, 3);
        let data = vec![1, 10, 5, 3];
        let result = params.apply(data).unwrap();
        assert_eq!(result, vec![10, 15, 18]);
    }

    #[test]
    fn png_up_filter() {
        // Filter 2 (Up): each byte is difference from the byte above.
        // Two rows, 3 columns.
        // Row 0 (filter=0 None): [10, 20, 30]
        // Row 1 (filter=2 Up):   [1,  2,  3] → [11, 22, 33]
        let params = default_params_with(12, 1, 8, 3);
        let data = vec![
            0, 10, 20, 30, // row 0: None
            2, 1, 2, 3, // row 1: Up
        ];
        let result = params.apply(data).unwrap();
        assert_eq!(result, vec![10, 20, 30, 11, 22, 33]);
    }

    #[test]
    fn png_average_filter() {
        // Filter 3 (Average): avg(left, above)
        // Row 0 (None):    [10, 20, 30]
        // Row 1 (Average): raw = [5, 5, 5]
        //   i=0: left=0, above=10 → avg=5, 5+5=10
        //   i=1: left=10, above=20 → avg=15, 5+15=20
        //   i=2: left=20, above=30 → avg=25, 5+25=30
        let params = default_params_with(13, 1, 8, 3);
        let data = vec![
            0, 10, 20, 30, // row 0: None
            3, 5, 5, 5, // row 1: Average
        ];
        let result = params.apply(data).unwrap();
        assert_eq!(result, vec![10, 20, 30, 10, 20, 30]);
    }

    #[test]
    fn png_paeth_filter() {
        // Filter 4 (Paeth): uses Paeth predictor function.
        // Row 0 (None): [10, 20, 30]
        // Row 1 (Paeth): raw = [0, 0, 0]
        //   i=0: a=0, b=10, c=0 → paeth=10, 0+10=10
        //   i=1: a=10, b=20, c=10 → paeth=20, 0+20=20
        //   i=2: a=20, b=30, c=20 → paeth=30, 0+30=30
        let params = default_params_with(14, 1, 8, 3);
        let data = vec![
            0, 10, 20, 30, // row 0: None
            4, 0, 0, 0, // row 1: Paeth
        ];
        let result = params.apply(data).unwrap();
        assert_eq!(result, vec![10, 20, 30, 10, 20, 30]);
    }

    #[test]
    fn paeth_predictor_fn_basic() {
        // When a=0, b=0, c=0: pa=0, pb=0, pc=0 → returns a=0
        assert_eq!(paeth_predictor(0, 0, 0), 0);
        // When a=10, b=20, c=10: pa=|20-10|=10, pb=|10-10|=0, pc=|10+20-20|=10
        // pb is smallest → returns b=20
        assert_eq!(paeth_predictor(10, 20, 10), 20);
    }

    #[test]
    fn png_sub_filter_rgb() {
        // 3 colors, 8 bpc, 2 columns → row_bytes = 6, bpp = 3
        // Filter 1 (Sub): each byte is difference from byte 3 positions left.
        // Input: [10, 20, 30, 1, 2, 3]
        // Reconstructed: [10, 20, 30, 11, 22, 33]
        let params = default_params_with(11, 3, 8, 2);
        let data = vec![1, 10, 20, 30, 1, 2, 3];
        let result = params.apply(data).unwrap();
        assert_eq!(result, vec![10, 20, 30, 11, 22, 33]);
    }
}
