//! Top-level parsing for PDF shading dictionaries and streams.
//!
//! Each shading type has its own decoder: function-based shadings in
//! `function_shading`, axial and radial ones in `gradient_shading`, and mesh streams
//! in `mesh_config` with the free-form, lattice, and patch-mesh modules. The entries
//! they share are read in `shading_attributes`. This module only dispatches by shading
//! type.

use pdf_graphics::point::Point;
use pdf_object_reader::{FromPdfObject, ObjectAccess, ObjectContext, ReadResult};

use crate::{
    free_form_mesh::FreeFormTriangles,
    gradient_geometry::GradientGeometry,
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
                let [x0, y0, x1, y1] = context.entries()?.required(b"Coords")?;
                Shading::Gradient {
                    geometry: GradientGeometry::Axial {
                        start: Point::new(x0, y0),
                        end: Point::new(x1, y1),
                    },
                    gradient: context.decode()?,
                }
            }
            ShadingType::Radial => {
                let [x0, y0, start_radius, x1, y1, end_radius] =
                    context.entries()?.required(b"Coords")?;
                Shading::Gradient {
                    geometry: GradientGeometry::Radial {
                        start: Point::new(x0, y0),
                        start_radius,
                        end: Point::new(x1, y1),
                        end_radius,
                    },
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
