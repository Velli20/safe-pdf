//! Parsing for Type 5 lattice-form Gouraud triangle meshes.

use crate::{
    error::PdfShadingError,
    mesh_bit_widths::VerticesPerRow,
    mesh_config::MeshRecords,
    mesh_decoder::{ColorReader, MeshDecoder},
    model::{MeshTriangle, MeshVertex},
};

/// The records of a Type 5 mesh: unflagged vertices laid out in rows.
pub(crate) struct LatticeTriangles;

impl MeshRecords for LatticeTriangles {
    const NAME: &'static str = "Lattice-form triangle mesh";
    type Framing = VerticesPerRow;
    type Element<C: Copy> = MeshTriangle<C>;

    fn read<R: ColorReader>(
        self,
        decoder: MeshDecoder<'_, R>,
        vertices_per_row: &VerticesPerRow,
    ) -> Result<Vec<MeshTriangle<R::Color>>, PdfShadingError> {
        triangles(decoder, vertices_per_row.count())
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
