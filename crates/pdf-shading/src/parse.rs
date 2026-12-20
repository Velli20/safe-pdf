//! Top-level parsing for PDF shading dictionaries and streams.
//!
//! Each shading type has its own decoder: function-based shadings in
//! `function_shading`, axial and radial ones in `gradient_shading`, and mesh streams
//! in `mesh_config` with the free-form, lattice, and patch-mesh modules. The entries
//! they share are read in `shading_attributes`. This module only dispatches by shading
//! type.

use pdf_object_reader::{FromPdfObject, ObjectAccess, ObjectContext, ReadResult};

use crate::{
    free_form_mesh::FreeFormTriangles,
    lattice_mesh::LatticeTriangles,
    mesh_config::MeshConfig,
    model::{Shading, ShadingType},
    patch_mesh_kind::PatchKind,
};

impl FromPdfObject for Shading {
    fn from_pdf_object(
        mut context: ObjectContext<'_, impl ObjectAccess + ?Sized>,
    ) -> ReadResult<Self> {
        let shading = match context.entries()?.required::<ShadingType>(b"ShadingType")? {
            ShadingType::FunctionBased => Shading::FunctionBased(context.decode()?),
            ShadingType::Axial => {
                let coords = context.entries()?.required(b"Coords")?;
                Shading::Axial {
                    coords,
                    gradient: context.decode()?,
                }
            }
            ShadingType::Radial => {
                let coords = context.entries()?.required(b"Coords")?;
                Shading::Radial {
                    coords,
                    gradient: context.decode()?,
                }
            }
            ShadingType::FreeFormTriangleMesh => {
                let config = context.decode::<MeshConfig<_>>()?;
                Shading::TriangleMesh {
                    triangles: config.elements(FreeFormTriangles)?,
                    attributes: config.attributes,
                }
            }
            ShadingType::LatticeFormTriangleMesh => {
                let config = context.decode::<MeshConfig<_>>()?;
                Shading::TriangleMesh {
                    triangles: config.elements(LatticeTriangles)?,
                    attributes: config.attributes,
                }
            }
            ShadingType::CoonsPatchMesh => {
                let config = context.decode::<MeshConfig<_>>()?;
                Shading::PatchMesh {
                    patches: config.elements(PatchKind::Coons)?,
                    attributes: config.attributes,
                }
            }
            ShadingType::TensorProductPatchMesh => {
                let config = context.decode::<MeshConfig<_>>()?;
                Shading::PatchMesh {
                    patches: config.elements(PatchKind::Tensor)?,
                    attributes: config.attributes,
                }
            }
        };
        Ok(shading)
    }
}
