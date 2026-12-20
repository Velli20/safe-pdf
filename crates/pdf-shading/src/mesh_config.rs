//! Stream configuration shared by Type 4, 5, 6, and 7 mesh shadings.

use bytes::Bytes;
use pdf_color_space::color_space::ColorSpace;
use pdf_function::function::Function;
use pdf_graphics::{color::Color, rect::Rect};
use pdf_object_reader::{
    FromPdfObject, ObjectAccess, ObjectContext, ReadResult, object_variant::ObjectVariant,
};

use crate::{
    error::PdfShadingError,
    mesh_bit_widths::{MeshBitWidths, SampleBitWidths, VerticesPerRow},
    mesh_decoder::MeshStreamDecoder,
};

/// Validated, owned values from a mesh shading stream.
///
/// Keeping the dictionary data together lets the stream parsers borrow one
/// stable configuration while they decode every vertex or patch.
pub(crate) struct MeshConfig<P = FlaggedPacking> {
    /// The shading color space.
    pub(crate) color_space: ColorSpace,
    /// Background color painted where a shading pattern's mesh does not cover.
    pub(crate) background: Option<Color>,
    /// Optional mesh bounding box in shading space.
    pub(crate) bbox: Option<Rect>,
    /// Optional anti-aliasing preference.
    pub(crate) anti_alias: Option<bool>,
    /// How the stream's records are packed; `None` when the shading is not a stream
    /// or does not describe the packing, so it has no records to decode.
    packing: Option<P>,
    /// Functions mapping one parametric value to a color; empty when colors are explicit.
    functions: Vec<Function>,
    /// The packed mesh data.
    pub(crate) data: Bytes,
}

/// Reads the mesh entries of a Type 4, 5, 6, or 7 shading stream.
///
/// A background that is malformed or whose components the color space rejects is
/// ignored rather than failing the shading.
impl<P: FromPdfObject> FromPdfObject for MeshConfig<P> {
    fn from_pdf_object(
        mut context: ObjectContext<'_, impl ObjectAccess + ?Sized>,
    ) -> ReadResult<Self> {
        // Records are packed in a stream described by its bit widths and decode
        // ranges. Without either there is nothing to read, and the shading paints
        // nothing rather than failing its page.
        let (packing, data) = match context.object() {
            ObjectVariant::Stream(stream) => {
                (context.reborrow().decode::<P>().ok(), stream.data.clone())
            }
            _ => (None, Bytes::new()),
        };
        let mut dictionary = context.entries()?;
        let color_space = dictionary.required::<ColorSpace>(b"ColorSpace")?;
        Ok(Self {
            background: dictionary
                .lenient::<Vec<f32>>(b"Background")
                .and_then(|components| color_space.apply(&components).ok()),
            color_space,
            bbox: dictionary
                .lenient::<Rect>(b"BBox")
                .map(|bbox| bbox.normalized()),
            anti_alias: dictionary.optional(b"AntiAlias")?,
            packing,
            functions: dictionary.optional_list(b"Function")?,
            data,
        })
    }
}

/// The layout of a flagged (Type 4, 6, or 7) mesh stream's packed records.
pub(crate) struct FlaggedPacking {
    /// Bit widths of the packed stream fields, including `/BitsPerFlag`.
    widths: MeshBitWidths,
    /// Ranges the packed coordinates and color components are mapped onto.
    decode: Vec<f32>,
}

/// Reads the bit widths and the required `/Decode` array of a Type 4, 6, or 7 stream.
impl FromPdfObject for FlaggedPacking {
    fn from_pdf_object(
        mut context: ObjectContext<'_, impl ObjectAccess + ?Sized>,
    ) -> ReadResult<Self> {
        let widths = context.reborrow().decode()?;
        Ok(Self {
            widths,
            decode: context.dictionary()?.required(b"Decode")?,
        })
    }
}

/// The layout of a Type 5 lattice-form mesh stream's packed records.
pub(crate) struct LatticePacking {
    /// Bit widths of the packed coordinates and color components.
    widths: SampleBitWidths,
    /// Number of vertices in each row of the lattice (`>= 2`).
    vertices_per_row: VerticesPerRow,
    /// Ranges the packed coordinates and color components are mapped onto.
    decode: Vec<f32>,
}

/// Reads the bit widths, `/VerticesPerRow`, and `/Decode` array of a Type 5 stream.
impl FromPdfObject for LatticePacking {
    fn from_pdf_object(
        mut context: ObjectContext<'_, impl ObjectAccess + ?Sized>,
    ) -> ReadResult<Self> {
        let widths = context.reborrow().decode()?;
        let vertices_per_row = context.reborrow().decode()?;
        Ok(Self {
            widths,
            vertices_per_row,
            decode: context.dictionary()?.required(b"Decode")?,
        })
    }
}

impl MeshConfig<FlaggedPacking> {
    /// Creates a decoder and flag width for this Type 4, 6, or 7 stream, or `None`
    /// when the stream's packing is not described and it has no records.
    pub(crate) fn flagged_decoder(
        &self,
        mesh_name: &'static str,
    ) -> Result<Option<(MeshStreamDecoder<'_>, u8)>, PdfShadingError> {
        let Some(packing) = &self.packing else {
            return Ok(None);
        };
        let decoder = MeshStreamDecoder::new(
            &self.data,
            packing.widths.sample,
            &packing.decode,
            &self.functions,
            &self.color_space,
            mesh_name,
        )?;
        Ok(Some((decoder, packing.widths.flag)))
    }
}

impl MeshConfig<LatticePacking> {
    /// Creates a decoder and row width for this Type 5 lattice stream, or `None`
    /// when the stream's packing is not described and it has no records.
    pub(crate) fn lattice_decoder(
        &self,
        mesh_name: &'static str,
    ) -> Result<Option<(MeshStreamDecoder<'_>, usize)>, PdfShadingError> {
        let Some(packing) = &self.packing else {
            return Ok(None);
        };
        let decoder = MeshStreamDecoder::new(
            &self.data,
            packing.widths,
            &packing.decode,
            &self.functions,
            &self.color_space,
            mesh_name,
        )?;
        Ok(Some((decoder, packing.vertices_per_row.count())))
    }
}
