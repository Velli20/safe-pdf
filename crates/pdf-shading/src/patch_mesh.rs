//! Parsing for Type 6 Coons and Type 7 tensor-product patch meshes.
//!
//! This module is the entry point for patch-mesh parsing. Dictionary parsing,
//! packed-stream decoding, and patch reconstruction live in dedicated sibling
//! modules so each stage can be understood independently.

use thiserror::Error;

use crate::{
    error::PdfShadingError,
    mesh_bit_widths::FlagWidth,
    mesh_config::MeshRecords,
    mesh_decoder::{ColorReader, MeshDecoder},
    model::MeshPatch,
    patch_mesh_kind::PatchKind,
    patch_mesh_parser::PatchMeshParser,
};

/// Errors produced while reconstructing Type 6 and Type 7 patch meshes.
#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum PatchMeshError {
    /// A continuation record appeared without a compatible preceding patch.
    #[error("{kind} continuation flag {flag} used without a previous patch")]
    ContinuationWithoutPreviousPatch { kind: &'static str, flag: u8 },
    /// Patch reconstruction did not produce the required fixed-size data.
    #[error("patch did not contain {expected}")]
    IncompletePatch { expected: &'static str },
    /// The stream did not contain any complete patches.
    #[error("stream did not contain any patches")]
    EmptyMesh,
}

/// The records of a Type 6 or Type 7 mesh: flagged patches that can share an edge.
impl MeshRecords for PatchKind {
    const NAME: &'static str = "Patch mesh";
    type Framing = FlagWidth;
    type Element<C: Copy> = MeshPatch<C>;

    fn read<R: ColorReader>(
        self,
        decoder: MeshDecoder<'_, R>,
        flag_width: &FlagWidth,
    ) -> Result<Vec<MeshPatch<R::Color>>, PdfShadingError> {
        PatchMeshParser::new(decoder, flag_width.bits(), self).parse()
    }
}
