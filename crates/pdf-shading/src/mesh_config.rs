//! Stream configuration shared by Type 4, 5, 6, and 7 mesh shadings.

use bytes::Bytes;
use pdf_function::function::Function;
use pdf_graphics::color::Color;
use pdf_object_reader::{
    FromPdfObject, ObjectAccess, ObjectContext, ReadResult, object_variant::ObjectVariant,
};

use crate::{
    error::PdfShadingError,
    mesh_bit_widths::SampleBitWidths,
    mesh_decoder::{ColorReader, MeshDecoder, MeshStreamDecoder},
    model::MeshElements,
    shading_attributes::ShadingAttributes,
};

/// Reconstructs the elements of one mesh type from its packed records.
pub(crate) trait MeshRecords {
    /// Human-readable mesh name used in decoder errors.
    const NAME: &'static str;

    /// What delimits the records, besides the widths of their coordinates and colors.
    type Framing: FromPdfObject;

    /// A triangle or patch whose vertices or corners hold values of type `C`.
    type Element<C: Copy>;

    /// Consumes the records `decoder` reads and reconstructs their elements.
    fn read<R: ColorReader>(
        self,
        decoder: MeshDecoder<'_, R>,
        framing: &Self::Framing,
    ) -> Result<Vec<Self::Element<R::Color>>, PdfShadingError>;
}

/// The elements the records `M` decode into, by how they are colored.
type RecordElements<M> =
    MeshElements<<M as MeshRecords>::Element<Color>, <M as MeshRecords>::Element<f32>>;

/// Validated, owned values from a mesh shading stream.
///
/// Keeping the dictionary data together lets the stream parsers borrow one
/// stable configuration while they decode every vertex or patch.
pub(crate) struct MeshConfig<F> {
    /// The entries every shading type has in common.
    pub(crate) attributes: ShadingAttributes,
    /// How the stream's records are packed; `None` when the shading is not a stream
    /// or does not describe the packing, so it has no records to decode.
    packing: Option<MeshPacking<F>>,
    /// Functions mapping one parametric value to a color; empty when colors are explicit.
    functions: Vec<Function>,
    /// The packed mesh data.
    data: Bytes,
}

/// Reads the mesh entries of a Type 4, 5, 6, or 7 shading stream.
impl<F: FromPdfObject> FromPdfObject for MeshConfig<F> {
    fn from_pdf_object(
        mut context: ObjectContext<'_, impl ObjectAccess + ?Sized>,
    ) -> ReadResult<Self> {
        // Records are packed in a stream described by its bit widths and decode
        // ranges. Without either there is nothing to read, and the shading paints
        // nothing rather than failing its page.
        let (packing, data) = match context.object() {
            ObjectVariant::Stream(stream) => {
                (context.reborrow().decode().ok(), stream.data.clone())
            }
            _ => (None, Bytes::new()),
        };
        Ok(Self {
            attributes: context.reborrow().decode()?,
            packing,
            functions: context.entries()?.optional_list(b"Function")?,
            data,
        })
    }
}

impl<F: FromPdfObject> MeshConfig<F> {
    /// Decodes the stream into the elements `records` reconstructs.
    ///
    /// A stream whose packing is not described has no records, so it has no elements.
    pub(crate) fn elements<M: MeshRecords<Framing = F>>(
        &self,
        records: M,
    ) -> Result<RecordElements<M>, PdfShadingError> {
        let Some(packing) = &self.packing else {
            return Ok(MeshElements::Direct(Vec::new()));
        };
        let decoder = MeshStreamDecoder::new(
            &self.data,
            packing.widths,
            &packing.decode,
            &self.functions,
            &self.attributes.color_space,
            M::NAME,
        )?;
        Ok(match decoder {
            MeshStreamDecoder::Direct(decoder) => {
                MeshElements::Direct(records.read(decoder, &packing.framing)?)
            }
            MeshStreamDecoder::Parametric { decoder, ramp } => MeshElements::Parametric {
                elements: records.read(decoder, &packing.framing)?,
                ramp,
            },
        })
    }
}

/// The layout of a mesh stream's packed records.
struct MeshPacking<F> {
    /// Bit widths of the packed coordinates and color components.
    widths: SampleBitWidths,
    /// What delimits the records.
    framing: F,
    /// Ranges the packed coordinates and color components are mapped onto.
    decode: Vec<f32>,
}

/// Reads the bit widths, the framing, and the required `/Decode` array of a mesh stream.
impl<F: FromPdfObject> FromPdfObject for MeshPacking<F> {
    fn from_pdf_object(
        mut context: ObjectContext<'_, impl ObjectAccess + ?Sized>,
    ) -> ReadResult<Self> {
        Ok(Self {
            widths: context.reborrow().decode()?,
            framing: context.reborrow().decode()?,
            decode: context.dictionary()?.required(b"Decode")?,
        })
    }
}
