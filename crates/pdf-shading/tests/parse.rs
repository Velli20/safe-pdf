//! End-to-end regression tests for shading parsing.

#![allow(clippy::expect_used, clippy::indexing_slicing)]

use std::collections::BTreeMap;

use pdf_object_reader::{
    EmptySource, dictionary::Dictionary, object_variant::ObjectVariant, stream::StreamObject,
};
use pdf_shading::{
    error::{FreeFormMeshError, MeshDecoderError, PatchMeshError, PdfShadingError},
    model::{MeshPatches, MeshTriangle, MeshTriangles, Shading, ShadingType},
};

fn integer(value: i64) -> ObjectVariant {
    ObjectVariant::Integer(value)
}

fn number_array(values: &[f32]) -> ObjectVariant {
    ObjectVariant::Array(
        values
            .iter()
            .map(|value| ObjectVariant::Real(f64::from(*value)))
            .collect(),
    )
}

fn type_2_rgb_function() -> ObjectVariant {
    ObjectVariant::Dictionary(Dictionary::from_iter(BTreeMap::from([
        (Vec::from(b"FunctionType"), integer(2)),
        (Vec::from(b"Domain"), number_array(&[0.0, 1.0])),
        (Vec::from(b"C0"), number_array(&[1.0, 0.0, 0.0])),
        (Vec::from(b"C1"), number_array(&[0.0, 0.0, 1.0])),
        (Vec::from(b"N"), ObjectVariant::Real(1.0)),
    ])))
}

fn free_form_stream(
    data: Vec<u8>,
    bits_per_flag: i64,
    component_pairs: usize,
    function: Option<ObjectVariant>,
) -> ObjectVariant {
    let mut decode = vec![0.0, 15.0, 0.0, 15.0];
    for _ in 0..component_pairs {
        decode.extend([0.0, 1.0]);
    }
    let mut entries = mesh_entries(4, 4, 4, bits_per_flag, decode);
    if let Some(function) = function {
        entries.insert(Vec::from(b"Function"), function);
    }

    shading_stream(entries, data)
}

fn patch_stream(
    shading_type: i64,
    data: Vec<u8>,
    widths: [i64; 3],
    decode: Vec<f32>,
    function: Option<ObjectVariant>,
) -> ObjectVariant {
    let [coordinate, component, flag] = widths;
    let mut entries = mesh_entries(shading_type, coordinate, component, flag, decode);
    if let Some(function) = function {
        entries.insert(Vec::from(b"Function"), function);
    }
    shading_stream(entries, data)
}

fn mesh_entries(
    shading_type: i64,
    bits_per_coordinate: i64,
    bits_per_component: i64,
    bits_per_flag: i64,
    decode: Vec<f32>,
) -> BTreeMap<Vec<u8>, ObjectVariant> {
    BTreeMap::from([
        (Vec::from(b"ShadingType"), integer(shading_type)),
        (
            Vec::from(b"ColorSpace"),
            pdf_object_reader::pdf_string::PdfString::from(
                b"DeviceRGB",
                pdf_object_reader::string_kind::StringKind::Name,
            ),
        ),
        (
            Vec::from(b"BitsPerCoordinate"),
            integer(bits_per_coordinate),
        ),
        (Vec::from(b"BitsPerComponent"), integer(bits_per_component)),
        (Vec::from(b"BitsPerFlag"), integer(bits_per_flag)),
        (Vec::from(b"Decode"), number_array(&decode)),
    ])
}

fn shading_stream(entries: BTreeMap<Vec<u8>, ObjectVariant>, data: Vec<u8>) -> ObjectVariant {
    ObjectVariant::Stream(StreamObject::new(
        1,
        0,
        Dictionary::from_iter(entries),
        data,
    ))
}

fn push_field(bits: &mut Vec<bool>, value: u32, width: usize) {
    for shift in (0..width).rev() {
        bits.push(value & (1_u32 << shift) != 0);
    }
}

fn encode_vertex(flag: u32, point: [u32; 2], components: &[u32], bits_per_flag: usize) -> Vec<u8> {
    encode_vertex_with_widths(flag, point, components, [4, 4, bits_per_flag])
}

fn encode_vertex_with_widths(
    flag: u32,
    point: [u32; 2],
    components: &[u32],
    widths: [usize; 3],
) -> Vec<u8> {
    let [coordinate_width, component_width, flag_width] = widths;
    let mut bits = Vec::new();
    push_field(&mut bits, flag, flag_width);
    push_field(&mut bits, point[0], coordinate_width);
    push_field(&mut bits, point[1], coordinate_width);
    for component in components {
        push_field(&mut bits, *component, component_width);
    }

    bits.chunks(8)
        .map(|chunk| {
            let value = chunk
                .iter()
                .fold(0_u8, |value, bit| (value << 1) | u8::from(*bit));
            value << (8_usize.saturating_sub(chunk.len()))
        })
        .collect()
}

fn append_vertex(
    data: &mut Vec<u8>,
    flag: u32,
    point: [u32; 2],
    components: &[u32],
    bits_per_flag: usize,
) {
    data.extend(encode_vertex(flag, point, components, bits_per_flag));
}

fn parsed_triangles(object: &ObjectVariant) -> Vec<MeshTriangle> {
    let shading = pdf_object_reader::ObjectReader::new(EmptySource)
        .read::<Shading>(object)
        .expect("triangle mesh should parse");
    match shading {
        Shading::TriangleMesh {
            triangles: MeshTriangles::Direct(triangles),
            ..
        } => triangles,
        _ => Vec::new(),
    }
}

fn lattice_entries(
    bits_per_coordinate: i64,
    bits_per_component: i64,
    vertices_per_row: i64,
    decode: Vec<f32>,
) -> BTreeMap<Vec<u8>, ObjectVariant> {
    BTreeMap::from([
        (Vec::from(b"ShadingType"), integer(5)),
        (
            Vec::from(b"ColorSpace"),
            pdf_object_reader::pdf_string::PdfString::from(
                b"DeviceRGB",
                pdf_object_reader::string_kind::StringKind::Name,
            ),
        ),
        (
            Vec::from(b"BitsPerCoordinate"),
            integer(bits_per_coordinate),
        ),
        (Vec::from(b"BitsPerComponent"), integer(bits_per_component)),
        (Vec::from(b"VerticesPerRow"), integer(vertices_per_row)),
        (Vec::from(b"Decode"), number_array(&decode)),
    ])
}

fn encode_lattice_vertex(point: [u32; 2], components: &[u32], widths: [usize; 2]) -> Vec<u8> {
    let [coordinate_width, component_width] = widths;
    let mut bits = Vec::new();
    push_field(&mut bits, point[0], coordinate_width);
    push_field(&mut bits, point[1], coordinate_width);
    for component in components {
        push_field(&mut bits, *component, component_width);
    }

    bits.chunks(8)
        .map(|chunk| {
            let value = chunk
                .iter()
                .fold(0_u8, |value, bit| (value << 1) | u8::from(*bit));
            value << (8_usize.saturating_sub(chunk.len()))
        })
        .collect()
}

fn append_patch_record(data: &mut Vec<u8>, flag: u8, point_count: usize, color_count: usize) {
    data.push(flag);
    for index in 0..point_count {
        data.extend([
            u8::try_from(index).expect("test point index fits in u8"),
            u8::try_from(index.saturating_add(1)).expect("test point index fits in u8"),
        ]);
    }
    for index in 0..color_count {
        let component =
            u8::try_from(index.saturating_mul(32)).expect("test color component fits in u8");
        data.extend([component, component, component]);
    }
}

fn patch_decode() -> Vec<f32> {
    vec![0.0, 255.0, 0.0, 255.0, 0.0, 1.0, 0.0, 1.0, 0.0, 1.0]
}

#[test]
fn parses_byte_aligned_free_form_triangle_vertices() {
    let mut data = Vec::new();
    append_vertex(&mut data, 0, [0, 0], &[15, 0, 0], 2);
    append_vertex(&mut data, 3, [15, 0], &[0, 15, 0], 2);
    append_vertex(&mut data, 3, [0, 15], &[0, 0, 15], 2);

    let triangles = parsed_triangles(&free_form_stream(data, 2, 3, None));

    assert_eq!(triangles.len(), 1);
    let triangle = triangles.first().expect("triangle should exist");
    let [red, green, blue] = triangle.vertices;
    assert_eq!(red.point, pdf_graphics::point::Point::new(0.0, 0.0));
    assert_eq!(green.point, pdf_graphics::point::Point::new(15.0, 0.0));
    assert_eq!(blue.point, pdf_graphics::point::Point::new(0.0, 15.0));
    assert_eq!(
        red.color,
        pdf_graphics::color::Color::from_rgb(1.0, 0.0, 0.0)
    );
    assert_eq!(
        green.color,
        pdf_graphics::color::Color::from_rgb(0.0, 1.0, 0.0)
    );
    assert_eq!(
        blue.color,
        pdf_graphics::color::Color::from_rgb(0.0, 0.0, 1.0)
    );
}

#[test]
fn parses_32_bit_mesh_coordinates() {
    let widths = [32, 8, 2];
    let mut data = Vec::new();
    data.extend(encode_vertex_with_widths(0, [0, 0], &[255, 0, 0], widths));
    data.extend(encode_vertex_with_widths(
        0,
        [u32::MAX, 0],
        &[0, 255, 0],
        widths,
    ));
    data.extend(encode_vertex_with_widths(
        0,
        [0, u32::MAX],
        &[0, 0, 255],
        widths,
    ));
    let object = shading_stream(
        mesh_entries(
            4,
            32,
            8,
            2,
            vec![0.0, 1.0, 0.0, 1.0, 0.0, 1.0, 0.0, 1.0, 0.0, 1.0],
        ),
        data,
    );

    let triangles = parsed_triangles(&object);
    let triangle = triangles.first().expect("triangle should exist");

    assert_eq!(
        triangle.vertices[1].point,
        pdf_graphics::point::Point::new(1.0, 0.0)
    );
    assert_eq!(
        triangle.vertices[2].point,
        pdf_graphics::point::Point::new(0.0, 1.0)
    );
}

#[test]
fn reconstructs_free_form_continuations_from_low_flag_bits() {
    let mut data = Vec::new();
    append_vertex(&mut data, 0, [0, 0], &[15, 0, 0], 4);
    append_vertex(&mut data, 0, [15, 0], &[0, 15, 0], 4);
    append_vertex(&mut data, 0, [0, 15], &[0, 0, 15], 4);
    append_vertex(&mut data, 0b1101, [15, 15], &[15, 15, 15], 4);
    append_vertex(&mut data, 0b1110, [8, 8], &[0, 0, 0], 4);

    let triangles = parsed_triangles(&free_form_stream(data, 4, 3, None));
    let first = triangles.first().expect("first triangle should exist");
    let second = triangles.get(1).expect("second triangle should exist");
    let third = triangles.get(2).expect("third triangle should exist");

    assert_eq!(
        second.vertices,
        [first.vertices[1], first.vertices[2], second.vertices[2]]
    );
    assert_eq!(
        third.vertices,
        [second.vertices[0], second.vertices[2], third.vertices[2]]
    );
}

#[test]
fn applies_optional_function_to_vertex_parameter() {
    let mut data = Vec::new();
    append_vertex(&mut data, 0, [0, 0], &[0], 2);
    append_vertex(&mut data, 0, [15, 0], &[15], 2);
    append_vertex(&mut data, 0, [0, 15], &[0], 2);

    let shading = pdf_object_reader::ObjectReader::new(EmptySource)
        .read::<Shading>(&free_form_stream(data, 2, 1, Some(type_2_rgb_function())))
        .expect("parametric free-form triangle mesh should parse");
    let (triangles, ramp) = match shading {
        Shading::TriangleMesh {
            triangles: MeshTriangles::Parametric { triangles, ramp },
            ..
        } => Some((triangles, ramp)),
        _ => None,
    }
    .expect("expected parametric triangle mesh");
    let triangle = triangles.first().expect("triangle should exist");

    assert_eq!(triangle.vertices[0].color, 0.0);
    assert_eq!(triangle.vertices[1].color, 1.0);
    assert_eq!(
        ramp.color_at(triangle.vertices[0].color),
        pdf_graphics::color::Color::from_rgb(1.0, 0.0, 0.0)
    );
    assert_eq!(
        ramp.color_at(triangle.vertices[1].color),
        pdf_graphics::color::Color::from_rgb(0.0, 0.0, 1.0)
    );
}

#[test]
fn rejects_invalid_or_incomplete_triangle_streams() {
    let empty = free_form_stream(Vec::new(), 2, 3, None);
    assert!(matches!(
        pdf_object_reader::ObjectReader::new(EmptySource).read::<Shading>(&empty),
        Err(pdf_object_reader::ObjectReadError::Decode { source, .. }) if matches!(source.downcast_ref::<PdfShadingError>(), Some(PdfShadingError::FreeFormMesh(FreeFormMeshError::EmptyMesh)))
    ));

    let missing_previous = free_form_stream(encode_vertex(1, [0, 0], &[15, 0, 0], 2), 2, 3, None);
    assert!(matches!(
        pdf_object_reader::ObjectReader::new(EmptySource).read::<Shading>(&missing_previous),
        Err(pdf_object_reader::ObjectReadError::Decode { source, .. }) if matches!(source.downcast_ref::<PdfShadingError>(), Some(PdfShadingError::FreeFormMesh(
            FreeFormMeshError::ContinuationWithoutPreviousTriangle { flag: 1 }
        )))
    ));

    let invalid_flag = free_form_stream(encode_vertex(3, [0, 0], &[15, 0, 0], 2), 2, 3, None);
    assert!(matches!(
        pdf_object_reader::ObjectReader::new(EmptySource).read::<Shading>(&invalid_flag),
        Err(pdf_object_reader::ObjectReadError::Decode { source, .. }) if matches!(source.downcast_ref::<PdfShadingError>(), Some(PdfShadingError::FreeFormMesh(
            FreeFormMeshError::InvalidEdgeFlag { flag: 3 }
        )))
    ));

    let incomplete = free_form_stream(encode_vertex(0, [0, 0], &[15, 0, 0], 2), 2, 3, None);
    assert!(matches!(
        pdf_object_reader::ObjectReader::new(EmptySource).read::<Shading>(&incomplete),
        Err(pdf_object_reader::ObjectReadError::Decode { source, .. }) if matches!(source.downcast_ref::<PdfShadingError>(), Some(PdfShadingError::FreeFormMesh(
            FreeFormMeshError::IncompleteTriangle
        )))
    ));

    let truncated = free_form_stream(vec![0], 2, 3, None);
    assert!(matches!(
        pdf_object_reader::ObjectReader::new(EmptySource).read::<Shading>(&truncated),
        Err(pdf_object_reader::ObjectReadError::Decode { source, .. }) if matches!(source.downcast_ref::<PdfShadingError>(), Some(PdfShadingError::MeshDecoder(
            MeshDecoderError::TruncatedSample
        )))
    ));
}

#[test]
fn parses_coons_and_tensor_patch_streams() {
    let cases = [(6, 12), (7, 16)];

    for (shading_type, point_count) in cases {
        let mut data = Vec::new();
        append_patch_record(&mut data, 0, point_count, 4);
        let object = patch_stream(shading_type, data, [8, 8, 8], patch_decode(), None);

        let shading = pdf_object_reader::ObjectReader::new(EmptySource)
            .read::<Shading>(&object)
            .expect("patch mesh should parse");
        assert!(matches!(
            shading,
            Shading::PatchMesh {
                patches: MeshPatches::Direct(ref patches),
                ..
            } if patches.len() == 1
        ));
    }
}

#[test]
fn patch_parser_uses_only_the_low_two_flag_bits() {
    let mut data = Vec::new();
    append_patch_record(&mut data, 0, 12, 4);
    append_patch_record(&mut data, 0b1111_1101, 8, 2);
    let object = patch_stream(6, data, [8, 8, 8], patch_decode(), None);

    let shading = pdf_object_reader::ObjectReader::new(EmptySource)
        .read::<Shading>(&object)
        .expect("patches should parse");
    assert!(matches!(
        shading,
        Shading::PatchMesh {
            patches: MeshPatches::Direct(ref patches),
            ..
        } if patches.len() == 2
    ));
}

#[test]
fn undescribed_mesh_packing_decodes_no_records_and_rejects_decode_arity() {
    let read = |object: &ObjectVariant| {
        pdf_object_reader::ObjectReader::new(EmptySource)
            .read::<Shading>(object)
            .expect("a mesh without usable packing should decode")
    };
    let is_empty = |shading: Shading| match shading {
        Shading::TriangleMesh { triangles, .. } => triangles.is_empty(),
        Shading::PatchMesh { patches, .. } => patches.is_empty(),
        _ => false,
    };

    // Invalid widths, and a mesh missing its widths and /Decode, have no records.
    for widths in [[3, 8, 8], [8, 3, 8], [8, 8, 1]] {
        assert!(is_empty(read(&patch_stream(
            6,
            vec![0; 64],
            widths,
            patch_decode(),
            None
        ))));
    }
    for shading_type in [4, 6, 7] {
        let mut entries = mesh_entries(shading_type, 8, 8, 8, patch_decode());
        for key in [&b"BitsPerCoordinate"[..], b"BitsPerFlag", b"Decode"] {
            entries.remove(key);
        }
        assert!(is_empty(read(&shading_stream(
            entries.clone(),
            vec![0; 64]
        ))));
        // A mesh shading must be a stream; a plain dictionary has no records.
        assert!(is_empty(read(&ObjectVariant::Dictionary(
            Dictionary::from_iter(entries)
        ))));
    }

    let short_decode = patch_stream(
        6,
        Vec::new(),
        [8, 8, 8],
        vec![0.0, 1.0, 0.0, 1.0, 0.0, 1.0],
        None,
    );
    assert!(matches!(
        pdf_object_reader::ObjectReader::new(EmptySource).read::<Shading>(&short_decode),
        Err(pdf_object_reader::ObjectReadError::Decode { source, .. }) if matches!(source.downcast_ref::<PdfShadingError>(), Some(PdfShadingError::MeshDecoder(
            MeshDecoderError::InvalidDecodeLength {
                expected: 10,
                actual: 6,
                ..
            }
        )))
    ));

    let function_decode = patch_stream(
        6,
        Vec::new(),
        [8, 8, 8],
        patch_decode(),
        Some(type_2_rgb_function()),
    );
    assert!(matches!(
        pdf_object_reader::ObjectReader::new(EmptySource).read::<Shading>(&function_decode),
        Err(pdf_object_reader::ObjectReadError::Decode { source, .. }) if matches!(source.downcast_ref::<PdfShadingError>(), Some(PdfShadingError::MeshDecoder(
            MeshDecoderError::InvalidDecodeLength {
                expected: 6,
                actual: 10,
                ..
            }
        )))
    ));
}

#[test]
fn rejects_empty_patch_stream_and_continuation_without_previous_patch() {
    let empty = patch_stream(6, Vec::new(), [8, 8, 8], patch_decode(), None);
    assert!(matches!(
        pdf_object_reader::ObjectReader::new(EmptySource).read::<Shading>(&empty),
        Err(pdf_object_reader::ObjectReadError::Decode { source, .. }) if matches!(source.downcast_ref::<PdfShadingError>(), Some(PdfShadingError::PatchMesh(PatchMeshError::EmptyMesh)))
    ));

    let continuation = patch_stream(6, vec![1], [8, 8, 8], patch_decode(), None);
    assert!(matches!(
        pdf_object_reader::ObjectReader::new(EmptySource).read::<Shading>(&continuation),
        Err(pdf_object_reader::ObjectReadError::Decode { source, .. }) if matches!(source.downcast_ref::<PdfShadingError>(), Some(PdfShadingError::PatchMesh(
            PatchMeshError::ContinuationWithoutPreviousPatch {
                kind: "Coons",
                flag: 1
            }
        )))
    ));
}

#[test]
fn parses_type5_lattice_mesh_diagonal_and_cell_layout() {
    // 2x2 lattice matching fx/shading/2_shading_type5_h.pdf:
    // row 0: a=(255,255) blue, b=(0,255) green
    // row 1: c=(255,0) magenta, d=(0,0) cyan
    // Triangles must share the b-c diagonal: [a, b, c] and [b, c, d].
    let data = vec![
        0xFF, 0xFF, 0x00, 0x00, 0xFF, // a
        0x00, 0xFF, 0x00, 0xFF, 0x00, // b
        0xFF, 0x00, 0xFF, 0x00, 0xFF, // c
        0x00, 0x00, 0x00, 0xFF, 0xFF, // d
    ];
    let object = shading_stream(lattice_entries(8, 8, 2, patch_decode()), data);

    let shading = pdf_object_reader::ObjectReader::new(EmptySource)
        .read::<Shading>(&object)
        .expect("Type 5 lattice mesh should parse");
    let triangles = match shading {
        Shading::TriangleMesh {
            shading_type: ShadingType::LatticeFormTriangleMesh,
            triangles: MeshTriangles::Direct(triangles),
            ..
        } => Some(triangles),
        _ => None,
    }
    .expect("expected direct lattice triangle mesh");

    assert_eq!(triangles.len(), 2);
    let p = pdf_graphics::point::Point::new;
    let rgb = pdf_graphics::color::Color::from_rgb;
    assert_eq!(
        triangles[0].vertices.map(|v| (v.point, v.color)),
        [
            (p(255.0, 255.0), rgb(0.0, 0.0, 1.0)),
            (p(0.0, 255.0), rgb(0.0, 1.0, 0.0)),
            (p(255.0, 0.0), rgb(1.0, 0.0, 1.0)),
        ]
    );
    assert_eq!(
        triangles[1].vertices.map(|v| (v.point, v.color)),
        [
            (p(0.0, 255.0), rgb(0.0, 1.0, 0.0)),
            (p(255.0, 0.0), rgb(1.0, 0.0, 1.0)),
            (p(0.0, 0.0), rgb(0.0, 1.0, 1.0)),
        ]
    );
}

#[test]
fn parses_byte_aligned_sub_byte_type5_lattice_vertices() {
    // 4-bit coordinates + 3x4-bit RGB = 20 bits per vertex, padded to 3 bytes.
    // 3 vertices/row x 2 rows = 6 vertices -> 2 cells -> 4 triangles.
    let mut data = Vec::new();
    for row in 0_u32..2 {
        for col in 0_u32..3 {
            data.extend(encode_lattice_vertex(
                [col * 5, row * 10],
                &[col * 5, row * 15, 0],
                [4, 4],
            ));
        }
    }
    let decode = vec![0.0, 15.0, 0.0, 15.0, 0.0, 1.0, 0.0, 1.0, 0.0, 1.0];
    let object = shading_stream(lattice_entries(4, 4, 3, decode), data);

    let triangles = parsed_triangles(&object);
    assert_eq!(triangles.len(), 4);
    assert_eq!(
        triangles[3].vertices[2].point,
        pdf_graphics::point::Point::new(10.0, 10.0)
    );
}

#[test]
fn parses_parametric_type5_lattice_mesh_with_function() {
    let mut data = Vec::new();
    for (x, y, t) in [(0_u32, 0_u32, 0_u32), (15, 0, 15), (0, 15, 0), (15, 15, 15)] {
        data.extend(encode_lattice_vertex([x, y], &[t], [4, 4]));
    }
    let mut entries = lattice_entries(4, 4, 2, vec![0.0, 15.0, 0.0, 15.0, 0.0, 1.0]);
    entries.insert(Vec::from(b"Function"), type_2_rgb_function());
    let object = shading_stream(entries, data);

    let shading = pdf_object_reader::ObjectReader::new(EmptySource)
        .read::<Shading>(&object)
        .expect("parametric Type 5 mesh should parse");
    let (triangles, ramp) = match shading {
        Shading::TriangleMesh {
            shading_type: ShadingType::LatticeFormTriangleMesh,
            triangles: MeshTriangles::Parametric { triangles, ramp },
            ..
        } => Some((triangles, ramp)),
        _ => None,
    }
    .expect("expected parametric lattice triangle mesh");
    assert_eq!(triangles.len(), 2);
    assert_eq!(triangles[0].vertices[0].color, 0.0);
    assert_eq!(triangles[0].vertices[1].color, 1.0);
    assert_eq!(
        ramp.color_at(0.0),
        pdf_graphics::color::Color::from_rgb(1.0, 0.0, 0.0)
    );
    assert_eq!(
        ramp.color_at(1.0),
        pdf_graphics::color::Color::from_rgb(0.0, 0.0, 1.0)
    );
}

#[test]
fn type5_lattice_handles_invalid_vertices_per_row_and_short_streams() {
    let read_triangles = |object: &ObjectVariant| {
        let shading = pdf_object_reader::ObjectReader::new(EmptySource)
            .read::<Shading>(object)
            .expect("malformed Type 5 mesh should decode gracefully");
        match shading {
            Shading::TriangleMesh { triangles, .. } => Some(triangles),
            _ => None,
        }
        .expect("expected triangle mesh")
    };

    // VerticesPerRow < 2, missing, or huge on a short stream -> empty mesh (no OOM).
    for vpr in [-1, 0, 1, 1_000_000_000] {
        let object = shading_stream(lattice_entries(8, 8, vpr, patch_decode()), vec![0; 20]);
        assert!(read_triangles(&object).is_empty());
    }

    // Fewer than two complete rows -> empty mesh.
    let one_row = shading_stream(lattice_entries(8, 8, 2, patch_decode()), vec![0; 10]);
    assert!(read_triangles(&one_row).is_empty());

    // Two complete rows plus a trailing incomplete row -> keeps the two complete rows (2 triangles).
    let with_trailing = shading_stream(lattice_entries(8, 8, 2, patch_decode()), vec![0; 27]);
    assert!(matches!(
        read_triangles(&with_trailing),
        MeshTriangles::Direct(ref triangles) if triangles.len() == 2
    ));

    // Non-stream dictionary -> empty mesh.
    let dict_only = ObjectVariant::Dictionary(Dictionary::from_iter(lattice_entries(
        8,
        8,
        2,
        patch_decode(),
    )));
    assert!(read_triangles(&dict_only).is_empty());

    // Wrong /Decode length -> InvalidDecodeLength error.
    let bad_decode = shading_stream(
        lattice_entries(8, 8, 2, vec![0.0, 1.0, 0.0, 1.0]),
        Vec::new(),
    );
    assert!(matches!(
        pdf_object_reader::ObjectReader::new(EmptySource).read::<Shading>(&bad_decode),
        Err(pdf_object_reader::ObjectReadError::Decode { source, .. }) if matches!(
            source.downcast_ref::<PdfShadingError>(),
            Some(PdfShadingError::MeshDecoder(MeshDecoderError::InvalidDecodeLength {
                expected: 10,
                actual: 4,
                ..
            }))
        )
    ));
}
