//! Layout information for packed PDF sample data.

/// Describes how packed sample codes are arranged in the input byte stream.
#[derive(Debug, Clone, Copy)]
pub enum SampleLayout {
    /// Treat the input as a single contiguous sample sequence.
    Contiguous {
        /// The total number of sample codes to read.
        sample_count: usize,
    },
    /// Treat the input as row-aligned image data with per-row padding.
    RowAligned {
        /// The number of pixels in each row.
        width: usize,
        /// The number of rows in the image.
        height: usize,
        /// The number of sample components per pixel.
        samples_per_pixel: usize,
    },
}

impl SampleLayout {
    /// Returns how many bytes hold every sample of this layout at `bits_per_sample`,
    /// counting the padding that ends each row of a row-aligned layout.
    pub fn byte_len(&self, bits_per_sample: usize) -> usize {
        match *self {
            Self::Contiguous { sample_count } => {
                sample_count.saturating_mul(bits_per_sample).div_ceil(8)
            }
            Self::RowAligned {
                width,
                height,
                samples_per_pixel,
            } => height.saturating_mul(
                width
                    .saturating_mul(samples_per_pixel)
                    .saturating_mul(bits_per_sample)
                    .div_ceil(8),
            ),
        }
    }
}
