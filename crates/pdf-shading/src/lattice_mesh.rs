//! Parsing for Type 5 lattice-form Gouraud triangle meshes.

use crate::{
    error::PdfShadingError,
    mesh_config::{LatticePacking, MeshConfig},
    mesh_decoder::{ColorReader, MeshDecoder, MeshStreamDecoder},
    model::{MeshTriangle, MeshTriangles, MeshVertex, Shading, ShadingType},
};

impl MeshConfig<LatticePacking> {
    /// Decodes this Type 5 stream into independent mesh triangles.
    pub(crate) fn lattice_form_triangle_mesh(self) -> Result<Shading, PdfShadingError> {
        let triangles = match self.lattice_decoder("Lattice-form triangle mesh")? {
            Some((MeshStreamDecoder::Direct(decoder), vertices_per_row)) => {
                MeshTriangles::Direct(triangles(decoder, vertices_per_row)?)
            }
            Some((MeshStreamDecoder::Parametric { decoder, ramp }, vertices_per_row)) => {
                MeshTriangles::Parametric {
                    triangles: triangles(decoder, vertices_per_row)?,
                    ramp,
                }
            }
            None => MeshTriangles::Direct(Vec::new()),
        };

        Ok(Shading::TriangleMesh {
            shading_type: ShadingType::LatticeFormTriangleMesh,
            color_space: self.color_space,
            background: self.background,
            bbox: self.bbox,
            anti_alias: self.anti_alias,
            triangles,
        })
    }
}

/// Reconstructs triangles row by row from a Type 5 lattice mesh stream.
///
/// Each adjacent pair of lattice cells `[a, b]` on row `i` and `[c, d]` on row
/// `i + 1` emits triangles `[a, b, c]` and `[b, c, d]`, sharing the `b — c`
/// diagonal per ISO 32000-1 §8.7.4.5.6. Reading stops before any incomplete
/// trailing row, and fewer than two complete rows yield an empty mesh.
fn triangles<R: ColorReader>(
    mut decoder: MeshDecoder<'_, R>,
    vertices_per_row: usize,
) -> Result<Vec<MeshTriangle<R::Color>>, PdfShadingError> {
    let Some(row_bytes) = vertices_per_row.checked_mul(decoder.vertex_byte_len()) else {
        return Ok(Vec::new());
    };
    let Some(mut previous) = read_row(&mut decoder, vertices_per_row, row_bytes)? else {
        return Ok(Vec::new());
    };

    let mut triangles = Vec::new();
    while let Some(current) = read_row(&mut decoder, vertices_per_row, row_bytes)? {
        for (&[a, b], &[c, d]) in previous.array_windows().zip(current.array_windows()) {
            triangles.push(MeshTriangle {
                vertices: [a, b, c],
            });
            triangles.push(MeshTriangle {
                vertices: [b, c, d],
            });
        }
        previous = current;
    }

    Ok(triangles)
}

/// Reads one complete row of `vertices_per_row` byte-aligned Type 5 vertices,
/// or returns `Ok(None)` when fewer than `row_bytes` remain.
fn read_row<R: ColorReader>(
    decoder: &mut MeshDecoder<'_, R>,
    vertices_per_row: usize,
    row_bytes: usize,
) -> Result<Option<Vec<MeshVertex<R::Color>>>, PdfShadingError> {
    if decoder.remaining_bytes() < row_bytes {
        return Ok(None);
    }

    let mut row = Vec::with_capacity(vertices_per_row);
    for _ in 0..vertices_per_row {
        let point = decoder.read_point()?;
        let color = decoder.read_color()?;
        decoder.align_to_byte();
        row.push(MeshVertex { point, color });
    }
    Ok(Some(row))
}
