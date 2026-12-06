//! Decoding of coordinates, colors, and flags from packed mesh samples.

use pdf_color_space::color_space::ColorSpace;
use pdf_decode::DecodeRange;
use pdf_function::function::Function;
use pdf_graphics::{color::Color, point::Point};
use pdf_utils::BitReader;
use thiserror::Error;

use crate::{color_stops::MeshColorRamp, error::PdfShadingError, mesh_bit_widths::SampleBitWidths};

/// Errors produced while validating and decoding packed mesh samples.
#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum MeshDecoderError {
    /// `/BitsPerCoordinate` is not one of the widths permitted by the PDF specification.
    #[error("invalid /BitsPerCoordinate value {value}")]
    InvalidBitsPerCoordinate { value: usize },
    /// `/BitsPerComponent` is not one of the widths permitted by the PDF specification.
    #[error("invalid /BitsPerComponent value {value}")]
    InvalidBitsPerComponent { value: usize },
    /// `/BitsPerFlag` is not one of the widths permitted by the PDF specification.
    #[error("invalid /BitsPerFlag value {value}")]
    InvalidBitsPerFlag { value: usize },
    /// `/VerticesPerRow` is less than the minimum of 2 required by the PDF specification.
    #[error("invalid /VerticesPerRow value {value}")]
    InvalidVerticesPerRow { value: i64 },
    /// The selected color space does not define any color components.
    #[error("{mesh} color space requires at least one component")]
    MissingColorComponents { mesh: &'static str },
    /// `/Decode` does not contain exactly the required coordinate and component ranges.
    #[error("{mesh} Decode array contains {actual} values; expected {expected}")]
    InvalidDecodeLength {
        mesh: &'static str,
        expected: usize,
        actual: usize,
    },
    /// A shading function did not produce its required color component.
    #[error("mesh shading function did not return a color component")]
    MissingFunctionColorComponent,
    /// The stream ended after only part of a packed sample was available.
    #[error("mesh stream ended in the middle of a sample")]
    TruncatedSample,
    /// The stream ended before a required sample began.
    #[error("mesh stream ended unexpectedly")]
    UnexpectedEndOfStream,
}

/// Decodes one vertex color or scalar parameter from a packed mesh stream.
pub(crate) trait ColorReader {
    /// The color representation stored on each decoded vertex or patch corner.
    type Color: Copy;

    /// Number of packed component samples read per vertex color.
    fn component_count(&self) -> usize;

    /// Reads and decodes one color value from `reader` using `component_width`.
    fn read(
        &self,
        reader: &mut MeshBitReader<'_>,
        component_width: u8,
    ) -> Result<Self::Color, PdfShadingError>;
}

/// Decodes explicit color components directly into the shading color space.
pub(crate) struct DirectColorReader<'a> {
    components: Vec<DecodeRange>,
    color_space: &'a ColorSpace,
}

impl ColorReader for DirectColorReader<'_> {
    type Color = Color;

    fn component_count(&self) -> usize {
        self.components.len()
    }

    fn read(
        &self,
        reader: &mut MeshBitReader<'_>,
        component_width: u8,
    ) -> Result<Color, PdfShadingError> {
        let inputs = self
            .components
            .iter()
            .map(|&range| reader.read_sample(component_width, range))
            .collect::<Result<Vec<_>, _>>()?;
        Ok(self.color_space.apply(&inputs)?)
    }
}

/// Decodes a single parametric value `t` to be mapped through a [`MeshColorRamp`].
pub(crate) struct ParametricColorReader {
    range: DecodeRange,
}

impl ColorReader for ParametricColorReader {
    type Color = f32;

    fn component_count(&self) -> usize {
        1
    }

    fn read(
        &self,
        reader: &mut MeshBitReader<'_>,
        component_width: u8,
    ) -> Result<f32, PdfShadingError> {
        reader.read_sample(component_width, self.range)
    }
}

/// A mesh decoder specialized for either direct vertex colors or a parametric function ramp.
pub(crate) enum MeshStreamDecoder<'a> {
    /// Vertices decode directly into RGBA colors.
    Direct(MeshDecoder<'a, DirectColorReader<'a>>),
    /// Vertices decode into scalar parameters mapped through `ramp` during rasterization.
    Parametric {
        /// Decoder yielding scalar `f32` vertex parameters.
        decoder: MeshDecoder<'a, ParametricColorReader>,
        /// Pre-sampled color ramp over the parameter `/Decode` range.
        ramp: MeshColorRamp,
    },
}

impl<'a> MeshStreamDecoder<'a> {
    /// Creates a direct or parametric mesh decoder after validating `/Decode`.
    pub(crate) fn new(
        data: &'a [u8],
        widths: SampleBitWidths,
        decode: &[f32],
        functions: &[Function],
        color_space: &'a ColorSpace,
        mesh_name: &'static str,
    ) -> Result<Self, PdfShadingError> {
        let color_input_count = if functions.is_empty() {
            color_space.num_color_components()
        } else {
            1
        };
        if color_input_count == 0 {
            return Err(MeshDecoderError::MissingColorComponents { mesh: mesh_name }.into());
        }

        let (x, y, components) = match decode.as_chunks::<2>() {
            ([x, y, components @ ..], []) if components.len() == color_input_count => {
                (x, y, components)
            }
            _ => {
                return Err(MeshDecoderError::InvalidDecodeLength {
                    mesh: mesh_name,
                    expected: color_input_count.saturating_add(2).saturating_mul(2),
                    actual: decode.len(),
                }
                .into());
            }
        };
        let range = |&[min, max]: &[f32; 2]| DecodeRange::new(min, max);
        let x = range(x)?;
        let y = range(y)?;

        if functions.is_empty() {
            let color_reader = DirectColorReader {
                components: components.iter().map(range).collect::<Result<_, _>>()?,
                color_space,
            };
            Ok(Self::Direct(MeshDecoder::new(
                data,
                widths,
                x,
                y,
                color_reader,
            )))
        } else {
            let &[param_bounds] = components else {
                return Err(MeshDecoderError::InvalidDecodeLength {
                    mesh: mesh_name,
                    expected: 6,
                    actual: decode.len(),
                }
                .into());
            };
            let param_range = range(&param_bounds)?;
            let ramp = MeshColorRamp::from_functions(functions, color_space, param_bounds)?;
            Ok(Self::Parametric {
                decoder: MeshDecoder::new(
                    data,
                    widths,
                    x,
                    y,
                    ParametricColorReader { range: param_range },
                ),
                ramp,
            })
        }
    }
}

/// Decodes the packed records of a mesh stream according to its `/Decode` array.
///
/// The decoder owns the stream cursor and turns packed fields into flags,
/// points, and colors; the mesh parsers only reconstruct triangles and
/// patches from those values.
pub(crate) struct MeshDecoder<'a, R: ColorReader> {
    reader: MeshBitReader<'a>,
    widths: SampleBitWidths,
    x: DecodeRange,
    y: DecodeRange,
    color_reader: R,
}

impl<'a, R: ColorReader> MeshDecoder<'a, R> {
    fn new(
        data: &'a [u8],
        widths: SampleBitWidths,
        x: DecodeRange,
        y: DecodeRange,
        color_reader: R,
    ) -> Self {
        Self {
            reader: MeshBitReader(BitReader::new(data)),
            widths,
            x,
            y,
            color_reader,
        }
    }

    /// Reads the next record's flag, or `None` when the stream ends cleanly.
    ///
    /// Only the two low bits carry meaning; the PDF format ignores the rest.
    pub(crate) fn read_flag(&mut self, flag_width: u8) -> Result<Option<u8>, PdfShadingError> {
        let flag = self.reader.read_field(flag_width)?;
        Ok(flag.map(|value| {
            let [low, ..] = value.to_le_bytes();
            low & 0b11
        }))
    }

    /// Reads and decodes one `(x, y)` coordinate pair.
    pub(crate) fn read_point(&mut self) -> Result<Point, PdfShadingError> {
        let width = self.widths.coordinate;
        let x = self.reader.read_sample(width, self.x)?;
        let y = self.reader.read_sample(width, self.y)?;
        Ok(Point::new(x, y))
    }

    /// Reads and decodes one vertex color or scalar parameter.
    pub(crate) fn read_color(&mut self) -> Result<R::Color, PdfShadingError> {
        self.color_reader
            .read(&mut self.reader, self.widths.component)
    }

    /// Skips the padding that ends a byte-aligned record.
    pub(crate) fn align_to_byte(&mut self) {
        self.reader.0.align_to_byte_boundary();
    }

    /// Returns the number of whole bytes remaining in the stream.
    pub(crate) fn remaining_bytes(&self) -> usize {
        self.reader.0.remaining_bytes()
    }

    /// Returns the byte-aligned size of one unflagged vertex record (coordinates + components).
    pub(crate) fn vertex_byte_len(&self) -> usize {
        let coord_bits = usize::from(self.widths.coordinate).saturating_mul(2);
        let color_bits = self
            .color_reader
            .component_count()
            .saturating_mul(usize::from(self.widths.component));
        coord_bits.saturating_add(color_bits).div_ceil(8)
    }
}

/// Reads fixed-width fields from a packed mesh stream.
pub(crate) struct MeshBitReader<'a>(BitReader<'a>);

impl MeshBitReader<'_> {
    /// Reads a field, distinguishing a clean end of stream from truncation.
    fn read_field(&mut self, width: u8) -> Result<Option<u32>, MeshDecoderError> {
        if self.0.exhausted() {
            return Ok(None);
        }
        self.0
            .read_bits_u32(width)
            .map(Some)
            .ok_or(MeshDecoderError::TruncatedSample)
    }

    /// Reads a required field and maps it into `range`.
    fn read_sample(&mut self, width: u8, range: DecodeRange) -> Result<f32, PdfShadingError> {
        let code = self
            .read_field(width)?
            .ok_or(MeshDecoderError::UnexpectedEndOfStream)?;
        Ok(range.map_code(code, width)?)
    }
}

#[cfg(test)]
#[path = "../tests/mesh_decoder.rs"]
mod tests;
