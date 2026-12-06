//! Parsing and validation of packed mesh bit widths.

use pdf_object_reader::{FromPdfObject, ObjectAccess, ObjectContext, ReadResult};

use crate::{error::PdfShadingError, mesh_decoder::MeshDecoderError};

/// Coordinate widths permitted by the PDF specification for `/BitsPerCoordinate`.
const VALID_COORDINATE_WIDTHS: [u8; 8] = [1, 2, 4, 8, 12, 16, 24, 32];

/// Color component widths permitted by the PDF specification for `/BitsPerComponent`.
const VALID_COMPONENT_WIDTHS: [u8; 6] = [1, 2, 4, 8, 12, 16];

/// Edge-flag widths permitted by the PDF specification for `/BitsPerFlag`.
const VALID_FLAG_WIDTHS: [u8; 3] = [2, 4, 8];

/// Coordinate and color-component bit widths shared by Type 4, 5, 6, and 7 mesh streams.
///
/// Every width is one of the values the PDF specification permits for its field.
#[derive(Debug, Clone, Copy)]
pub(crate) struct SampleBitWidths {
    /// Number of bits used to encode each coordinate component.
    pub(crate) coordinate: u8,
    /// Number of bits used to encode each color component or function input.
    pub(crate) component: u8,
}

/// Reads the required `/BitsPerCoordinate` and `/BitsPerComponent` entries.
impl FromPdfObject for SampleBitWidths {
    fn from_pdf_object(context: ObjectContext<'_, impl ObjectAccess + ?Sized>) -> ReadResult<Self> {
        let mut context = context.dictionary()?;
        Ok(Self::new(
            context.required(b"BitsPerCoordinate")?,
            context.required(b"BitsPerComponent")?,
        )?)
    }
}

impl SampleBitWidths {
    /// Validates coordinate and component widths against the values permitted by the PDF spec.
    fn new(coordinate: usize, component: usize) -> Result<Self, PdfShadingError> {
        Ok(Self {
            coordinate: find_width(&VALID_COORDINATE_WIDTHS, coordinate)
                .ok_or(MeshDecoderError::InvalidBitsPerCoordinate { value: coordinate })?,
            component: find_width(&VALID_COMPONENT_WIDTHS, component)
                .ok_or(MeshDecoderError::InvalidBitsPerComponent { value: component })?,
        })
    }
}

/// Bit widths used to decode packed fields in a Type 4, 6, or 7 mesh stream.
///
/// Every width is one of the values the PDF specification permits for its field.
#[derive(Debug, Clone, Copy)]
pub(crate) struct MeshBitWidths {
    /// Coordinate and color-component bit widths.
    pub(crate) sample: SampleBitWidths,
    /// Number of bits used to encode each vertex or patch edge flag.
    pub(crate) flag: u8,
}

/// Reads the required `/BitsPerCoordinate`, `/BitsPerComponent`, and `/BitsPerFlag` entries.
impl FromPdfObject for MeshBitWidths {
    fn from_pdf_object(
        mut context: ObjectContext<'_, impl ObjectAccess + ?Sized>,
    ) -> ReadResult<Self> {
        let sample = context.reborrow().decode()?;
        let flag = context.dictionary()?.required(b"BitsPerFlag")?;
        Ok(Self {
            sample,
            flag: find_width(&VALID_FLAG_WIDTHS, flag)
                .ok_or(MeshDecoderError::InvalidBitsPerFlag { value: flag })
                .map_err(PdfShadingError::from)?,
        })
    }
}

/// Validated `/VerticesPerRow` count (`>= 2`) for a Type 5 lattice-form triangle mesh.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct VerticesPerRow(usize);

impl VerticesPerRow {
    /// Returns the number of vertices in each lattice row (always at least 2).
    pub(crate) const fn count(self) -> usize {
        self.0
    }
}

/// Reads and validates the required `/VerticesPerRow` entry (`>= 2`).
impl FromPdfObject for VerticesPerRow {
    fn from_pdf_object(context: ObjectContext<'_, impl ObjectAccess + ?Sized>) -> ReadResult<Self> {
        let value: i64 = context.dictionary()?.required(b"VerticesPerRow")?;
        let count = usize::try_from(value)
            .ok()
            .filter(|&count| count >= 2)
            .ok_or(MeshDecoderError::InvalidVerticesPerRow { value })
            .map_err(PdfShadingError::from)?;
        Ok(Self(count))
    }
}

fn find_width(allowed: &[u8], value: usize) -> Option<u8> {
    allowed
        .iter()
        .copied()
        .find(|&width| usize::from(width) == value)
}

#[cfg(test)]
#[path = "../tests/mesh_bit_widths.rs"]
mod tests;
