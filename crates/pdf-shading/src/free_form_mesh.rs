//! Parsing for Type 4 free-form Gouraud triangle meshes.

use thiserror::Error;

use crate::{
    error::PdfShadingError,
    mesh_config::{FlaggedPacking, MeshConfig},
    mesh_decoder::{ColorReader, MeshDecoder, MeshStreamDecoder},
    model::{MeshTriangle, MeshTriangles, MeshVertex, Shading, ShadingType},
};

/// Errors produced while reconstructing a Type 4 free-form triangle mesh.
#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum FreeFormMeshError {
    /// A continuation record appeared before any complete triangle.
    #[error("continuation flag {flag} used without a previous triangle")]
    ContinuationWithoutPreviousTriangle { flag: u8 },
    /// A vertex record used an edge flag that is not defined for a Type 4 mesh.
    #[error("invalid edge flag {flag}")]
    InvalidEdgeFlag { flag: u8 },
    /// The stream ended before all three vertices of a triangle were decoded.
    #[error("stream ended before completing a triangle")]
    IncompleteTriangle,
    /// The stream did not contain any complete triangles.
    #[error("stream did not contain any triangles")]
    EmptyMesh,
}

impl MeshConfig<FlaggedPacking> {
    /// Decodes this Type 4 stream into independent mesh triangles.
    pub(crate) fn free_form_triangle_mesh(self) -> Result<Shading, PdfShadingError> {
        let triangles = match self.flagged_decoder("Free-form triangle mesh")? {
            Some((MeshStreamDecoder::Direct(decoder), flag_width)) => {
                MeshTriangles::Direct(decoder.triangles(flag_width)?)
            }
            Some((MeshStreamDecoder::Parametric { decoder, ramp }, flag_width)) => {
                MeshTriangles::Parametric {
                    triangles: decoder.triangles(flag_width)?,
                    ramp,
                }
            }
            None => MeshTriangles::Direct(Vec::new()),
        };

        Ok(Shading::TriangleMesh {
            shading_type: ShadingType::FreeFormTriangleMesh,
            color_space: self.color_space,
            background: self.background,
            bbox: self.bbox,
            anti_alias: self.anti_alias,
            triangles,
        })
    }
}

/// A decoded Type 4 vertex paired with its two-bit edge flag.
struct FlaggedVertex<C> {
    flag: u8,
    vertex: MeshVertex<C>,
}

/// Reconstruction of triangles from Type 4 vertex records.
impl<R: ColorReader> MeshDecoder<'_, R> {
    /// Consumes all complete vertex records and reconstructs their triangles.
    ///
    /// Flag 0 starts a new triangle from the next three vertices; flags 1 and 2
    /// form a triangle from one vertex and an edge of the preceding triangle.
    fn triangles(mut self, flag_width: u8) -> Result<Vec<MeshTriangle<R::Color>>, PdfShadingError> {
        let mut triangles = Vec::<MeshTriangle<R::Color>>::new();

        while let Some(FlaggedVertex { flag, vertex }) = self.read_vertex(flag_width)? {
            let vertices = match (flag, triangles.last()) {
                (0, _) => [
                    vertex,
                    self.read_required_vertex(flag_width)?,
                    self.read_required_vertex(flag_width)?,
                ],
                (1, Some(previous)) => {
                    let [_, second, third] = previous.vertices;
                    [second, third, vertex]
                }
                (2, Some(previous)) => {
                    let [first, _, third] = previous.vertices;
                    [first, third, vertex]
                }
                (1 | 2, None) => {
                    return Err(
                        FreeFormMeshError::ContinuationWithoutPreviousTriangle { flag }.into(),
                    );
                }
                _ => return Err(FreeFormMeshError::InvalidEdgeFlag { flag }.into()),
            };
            triangles.push(MeshTriangle { vertices });
        }

        if triangles.is_empty() {
            return Err(FreeFormMeshError::EmptyMesh.into());
        }
        Ok(triangles)
    }

    /// Reads a vertex that must exist to complete the current triangle; its flag is ignored.
    fn read_required_vertex(
        &mut self,
        flag_width: u8,
    ) -> Result<MeshVertex<R::Color>, PdfShadingError> {
        let FlaggedVertex { vertex, .. } = self
            .read_vertex(flag_width)?
            .ok_or(FreeFormMeshError::IncompleteTriangle)?;
        Ok(vertex)
    }

    /// Reads one byte-aligned Type 4 vertex record.
    fn read_vertex(
        &mut self,
        flag_width: u8,
    ) -> Result<Option<FlaggedVertex<R::Color>>, PdfShadingError> {
        let Some(flag) = self.read_flag(flag_width)? else {
            return Ok(None);
        };
        let point = self.read_point()?;
        let color = self.read_color()?;
        self.align_to_byte();
        Ok(Some(FlaggedVertex {
            flag,
            vertex: MeshVertex { point, color },
        }))
    }
}
