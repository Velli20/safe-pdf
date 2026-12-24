#![allow(clippy::expect_used)]

use pdf_color_space::color_space::ColorSpace;
use pdf_graphics::{color::Color, point::Point, rect::Rect, transform::Transform};
use pdf_shading::{
    color_stops::{ColorStops, MeshColorRamp},
    model::{MeshTriangle, MeshTriangles, MeshVertex, Shading},
    paint::{ShadingPaint, ShadingSource},
    shading_attributes::ShadingAttributes,
};

#[test]
fn builds_transformed_free_form_triangle_raster_paint() {
    let shading = Shading::TriangleMesh {
        attributes: ShadingAttributes {
            color_space: ColorSpace::DeviceRGB,
            background: None,
            bbox: None,
        },
        triangles: MeshTriangles::Direct(vec![MeshTriangle {
            vertices: [
                MeshVertex {
                    point: Point::new(0.0, 0.0),
                    color: Color::from_rgb(1.0, 0.0, 0.0),
                },
                MeshVertex {
                    point: Point::new(4.0, 0.0),
                    color: Color::from_rgb(0.0, 1.0, 0.0),
                },
                MeshVertex {
                    point: Point::new(0.0, 4.0),
                    color: Color::from_rgb(0.0, 0.0, 1.0),
                },
            ],
        }]),
    };

    let paint = shading
        .paint(&Transform::from_translate(2.0, 3.0), None)
        .expect("free-form triangle mesh should build raster paint");
    let ShadingPaint {
        source: ShadingSource::RasterImage(image),
        transform,
        ..
    } = paint
    else {
        return;
    };

    assert_eq!(image.width, 4);
    assert_eq!(image.height, 4);
    assert_eq!(transform, Transform::from_translate(2.0, 3.0));
    assert!(
        image
            .data
            .as_chunks::<4>()
            .0
            .iter()
            .any(|[_, _, _, alpha]| *alpha == u8::MAX)
    );
    assert!(image.data.as_chunks::<4>().0.contains(&[0, 0, 0, 0]));
}

#[test]
fn free_form_triangle_mesh_falls_back_from_empty_bbox_to_geometry() {
    let shading = Shading::TriangleMesh {
        attributes: ShadingAttributes {
            color_space: ColorSpace::DeviceRGB,
            background: None,
            bbox: Some(Rect {
                left: 0.0,
                top: 0.0,
                right: 0.0,
                bottom: 0.0,
            }),
        },
        triangles: MeshTriangles::Direct(vec![MeshTriangle {
            vertices: [
                MeshVertex {
                    point: Point::new(10.0, 20.0),
                    color: Color::from_rgb(1.0, 0.0, 0.0),
                },
                MeshVertex {
                    point: Point::new(30.0, 20.0),
                    color: Color::from_rgb(0.0, 1.0, 0.0),
                },
                MeshVertex {
                    point: Point::new(10.0, 40.0),
                    color: Color::from_rgb(0.0, 0.0, 1.0),
                },
            ],
        }]),
    };

    let paint = shading
        .paint(&Transform::identity(), None)
        .expect("triangle geometry should provide bounds");
    let ShadingPaint {
        source: ShadingSource::RasterImage(image),
        transform,
        ..
    } = paint
    else {
        return;
    };

    assert_eq!(image.width, 20);
    assert_eq!(image.height, 20);
    assert_eq!(transform, Transform::from_translate(10.0, 20.0));
}

#[test]
fn fully_degenerate_free_form_mesh_builds_transparent_paint() {
    let vertex = MeshVertex {
        point: Point::new(5.0, 5.0),
        color: Color::from_rgb(1.0, 0.0, 0.0),
    };
    let shading = Shading::TriangleMesh {
        attributes: ShadingAttributes {
            color_space: ColorSpace::DeviceRGB,
            background: None,
            bbox: None,
        },
        triangles: MeshTriangles::Direct(vec![MeshTriangle {
            vertices: [vertex; 3],
        }]),
    };

    let paint = shading
        .paint(&Transform::identity(), None)
        .expect("degenerate mesh should be a no-op");
    let ShadingSource::RasterImage(image) = paint.source else {
        return;
    };

    assert_eq!(image.width, 1);
    assert_eq!(image.height, 1);
    assert_eq!(image.data.as_ref(), [0, 0, 0, 0]);
}

#[test]
fn gradient_preparation_normalizes_colors() {
    let paint = ShadingPaint::linear_gradient(
        Point::new(0.0, 0.0),
        Point::new(10.0, 0.0),
        &ColorStops {
            positions: [0.0, 1.0].into(),
            colors: [
                Color::from_rgba(-1.0, 0.5, 2.0, 1.5),
                Color::from_rgb(0.0, 0.0, 0.0),
            ]
            .into(),
        },
        Transform::identity(),
    )
    .expect("gradient should be prepared");

    let ShadingSource::LinearGradient { stops, .. } = paint.source else {
        return;
    };
    assert_eq!(
        stops.colors.first(),
        Some(&Color::from_rgba(0.0, 0.5, 1.0, 1.0))
    );
}

#[test]
fn gradient_preparation_rejects_singular_transform() {
    let result = ShadingPaint::linear_gradient(
        Point::new(0.0, 0.0),
        Point::new(10.0, 0.0),
        &ColorStops {
            positions: [0.0, 1.0].into(),
            colors: [
                Color::from_rgb(0.0, 0.0, 0.0),
                Color::from_rgb(1.0, 1.0, 1.0),
            ]
            .into(),
        },
        Transform::from_scale(0.0, 1.0),
    );

    assert!(result.is_err());
}

#[test]
fn parametric_triangle_mesh_evaluates_ramp_at_interpolated_parameter() {
    // Ramp peaks at pure yellow at t = 0.5 between pure blue (t = 0) and pure red (t = 1).
    let ramp = MeshColorRamp::Sampled {
        domain: pdf_graphics::Interval::UNIT,
        stops: ColorStops {
            positions: [0.0, 0.5, 1.0].into(),
            colors: [
                Color::from_rgb(0.0, 0.0, 1.0),
                Color::from_rgb(1.0, 1.0, 0.0),
                Color::from_rgb(1.0, 0.0, 0.0),
            ]
            .into(),
        },
    };
    let shading = Shading::TriangleMesh {
        attributes: ShadingAttributes {
            color_space: ColorSpace::DeviceRGB,
            background: None,
            bbox: None,
        },
        triangles: MeshTriangles::Parametric {
            elements: vec![
                MeshTriangle {
                    vertices: [
                        MeshVertex {
                            point: Point::new(0.0, 0.0),
                            color: 0.0,
                        },
                        MeshVertex {
                            point: Point::new(10.0, 0.0),
                            color: 1.0,
                        },
                        MeshVertex {
                            point: Point::new(0.0, 10.0),
                            color: 0.0,
                        },
                    ],
                },
                MeshTriangle {
                    vertices: [
                        MeshVertex {
                            point: Point::new(10.0, 0.0),
                            color: 1.0,
                        },
                        MeshVertex {
                            point: Point::new(0.0, 10.0),
                            color: 0.0,
                        },
                        MeshVertex {
                            point: Point::new(10.0, 10.0),
                            color: 1.0,
                        },
                    ],
                },
            ],
            ramp,
        },
    };

    let paint = shading
        .paint(&Transform::identity(), None)
        .expect("parametric mesh should rasterize");
    let ShadingSource::RasterImage(image) = paint.source else {
        assert!(matches!(paint.source, ShadingSource::RasterImage(_)));
        return;
    };
    // Center column (x = 4.5 / 5.5 -> t ~ 0.45 / 0.55) must have high green (yellow band),
    // whereas interpolating vertex RGB directly between blue (0,0,1) and red (1,0,0) would have G = 0.
    let (pixels, _) = image.data.as_chunks::<4>();
    let center = pixels
        .get(5_usize.saturating_mul(image.width).saturating_add(5))
        .copied()
        .expect("center pixel should exist");
    assert!(
        center[1] > 200,
        "expected yellow ridge from parametric interpolation, got {center:?}"
    );
}
