#![allow(clippy::expect_used, clippy::panic)]

mod common;

use std::{collections::HashMap, sync::Arc};

use common::{content_stream, replay};
use pdf_canvas::{error::PdfCanvasError, pdf_canvas::PdfCanvas, recording_canvas::RecordingCanvas};
use pdf_content_stream::ContentStream;
use pdf_document::page::PdfPage;
use pdf_document::page_geometry::PageGeometry;
use pdf_graphics::{
    AlphaConstant, BlendMode, DashPattern, MaskMode, color::Color, rect::Rect, transform::Transform,
};
use pdf_object_reader::pdf_name::PdfName;
use pdf_resources::{
    external_graphics_state::{DashSelection, ExternalGraphicsState, SoftMaskSelection},
    form::{FormAttributes, FormXObject, TransparencyGroup},
    resource::Resource,
    resources::Resources,
    soft_mask::SoftMask,
};
use pdf_text_engine::FontSystem;

fn render(
    stream: &ContentStream,
    resources: &Arc<Resources>,
) -> Result<RecordingCanvas, PdfCanvasError> {
    let page = PdfPage {
        geometry: PageGeometry {
            media_box: Some(Rect::new(100.0, 100.0)),
            ..Default::default()
        },
        ..PdfPage::default()
    };
    let mut recording = RecordingCanvas::new(100.0, 100.0);
    {
        let mut canvas = PdfCanvas::new(&mut recording, &page, None, FontSystem::bundled())?;
        canvas.render_content_stream(stream, None, None, Some(Arc::clone(resources)))?;
    }
    Ok(recording)
}

fn graphics_state_resource(state: ExternalGraphicsState) -> Resources {
    Resources {
        ext_g_states: HashMap::from([(
            PdfName::from(b"GS0"),
            pdf_object_reader::ObjectHandle::from(state),
        )]),
        ..Default::default()
    }
}

#[test]
fn unmatched_restore_graphics_state_is_ignored() {
    let resources = Arc::new(Resources::default());
    let stream = content_stream(b"Q q Q Q");

    let recording = render(&stream, &resources).expect("unmatched restores should be ignored");

    let observer = replay(&recording);
    assert_eq!(observer.save_count, 2);
    assert_eq!(observer.restore_count, 2);
}

#[test]
fn external_graphics_state_dash_pattern_is_used_for_strokes() {
    let resources = Arc::new(graphics_state_resource(ExternalGraphicsState {
        dash_pattern: Some(DashSelection {
            pattern: DashPattern::new(vec![3.0, 1.0], 2.0)
                .expect("dash pattern should be valid")
                .map(Arc::new),
        }),
        ..Default::default()
    }));
    let stream = content_stream(b"/GS0 gs 0 0 m 10 0 l S");

    let recording = render(&stream, &resources).expect("content stream should render");

    let observer = replay(&recording);
    let dash_pattern = observer
        .stroke_styles
        .first()
        .expect("one stroke should be recorded")
        .dash_pattern
        .as_ref()
        .expect("stroke should retain its dash pattern");
    assert_eq!(dash_pattern.intervals, vec![3.0, 1.0]);
    assert_eq!(dash_pattern.phase, 2.0);
}

#[test]
fn soft_mask_form_with_zero_area_bbox_is_ignored() {
    let form = FormXObject {
        attributes: FormAttributes {
            bbox: Some(Rect {
                left: 5.0,
                top: 10.0,
                right: 5.0,
                bottom: 20.0,
            }),
            matrix: Transform::default(),
            group: None,
        },
        resources: None,
        structure_key: None,
        content_stream: ContentStream::default(),
    };
    let resources = Arc::new(graphics_state_resource(ExternalGraphicsState {
        soft_mask: Some(SoftMaskSelection::Mask(
            pdf_object_reader::ObjectHandle::from(SoftMask {
                mask_type: MaskMode::Alpha,
                transfer: None,
                backdrop: None,
                shape: form.into(),
            }),
        )),
        ..Default::default()
    }));
    let stream = content_stream(b"/GS0 gs");

    let recording = render(&stream, &resources).expect("zero-area soft mask should be ignored");

    let observer = replay(&recording);
    assert_eq!(observer.begin_mask_count, 0);
}

#[test]
fn soft_mask_applies_to_a_transparency_group_as_one_object() {
    let mask_group = FormXObject {
        attributes: FormAttributes {
            bbox: Some(Rect {
                left: 0.0,
                top: 0.0,
                right: 10.0,
                bottom: 10.0,
            }),
            matrix: Transform::default(),
            group: Some(TransparencyGroup {
                isolated: false,
                knockout: false,
            }),
        },
        resources: None,
        structure_key: None,
        content_stream: content_stream(b"0 0 10 10 re f"),
    };
    let group = FormXObject {
        attributes: FormAttributes {
            bbox: None,
            matrix: Transform::default(),
            group: Some(TransparencyGroup {
                isolated: false,
                knockout: false,
            }),
        },
        resources: Some(pdf_object_reader::ObjectHandle::from(
            graphics_state_resource(ExternalGraphicsState {
                soft_mask: Some(SoftMaskSelection::Remove),
                ..Default::default()
            }),
        )),
        structure_key: None,
        content_stream: content_stream(b"/GS0 gs 0 0 5 5 re f 5 5 5 5 re f"),
    };
    let mut resources = graphics_state_resource(ExternalGraphicsState {
        soft_mask: Some(SoftMaskSelection::Mask(
            pdf_object_reader::ObjectHandle::from(SoftMask {
                mask_type: MaskMode::Alpha,
                transfer: None,
                backdrop: None,
                shape: mask_group.into(),
            }),
        )),
        ..Default::default()
    });
    resources.xobjects = HashMap::from([(
        PdfName::from(b"Fm0"),
        pdf_object_reader::ObjectHandle::from(Resource::from(group)),
    )]);
    let stream = content_stream(b"/GS0 gs /Fm0 Do");

    let recording = render(&stream, &Arc::new(resources)).expect("masked group should render");

    let observer = replay(&recording);
    assert_eq!(observer.begin_mask_count, 1);
    assert_eq!(observer.fill_colors.len(), 2);
}

#[test]
fn luminosity_soft_mask_backdrop_covers_the_area_outside_the_group() {
    // A white `/BC` gives full coverage outside the group's 10 x 10 bounds, so the mask
    // spans the 100 x 100 page and paints the backdrop before the group's black fill.
    let mask_group = FormXObject {
        attributes: FormAttributes {
            bbox: Some(Rect {
                left: 0.0,
                top: 0.0,
                right: 10.0,
                bottom: 10.0,
            }),
            matrix: Transform::default(),
            group: Some(TransparencyGroup {
                isolated: false,
                knockout: false,
            }),
        },
        resources: None,
        structure_key: None,
        content_stream: content_stream(b"0 g 0 0 10 10 re f"),
    };
    let resources = Arc::new(graphics_state_resource(ExternalGraphicsState {
        soft_mask: Some(SoftMaskSelection::Mask(
            pdf_object_reader::ObjectHandle::from(SoftMask {
                mask_type: MaskMode::Luminosity,
                transfer: None,
                backdrop: Some(Color::from_rgb(1.0, 1.0, 1.0)),
                shape: mask_group.into(),
            }),
        )),
        ..Default::default()
    }));
    let stream = content_stream(b"/GS0 gs 0 0 100 100 re f");

    let recording = render(&stream, &resources).expect("masked fill should render");

    let observer = replay(&recording);
    let [(width, height, fills)] = observer.masks.as_slice() else {
        panic!("one mask should apply, got {}", observer.masks.len());
    };
    assert_eq!((*width, *height), (100.0, 100.0));
    assert_eq!(
        fills.as_slice(),
        &[Color::from_rgb(1.0, 1.0, 1.0), Color::from_gray(0.0)]
    );
}

#[test]
fn transparency_group_composites_with_the_alpha_and_blend_mode_active_at_do() {
    // The group's own `gs` restores full opacity and Normal blending for its contents.
    let group = FormXObject {
        attributes: FormAttributes {
            bbox: None,
            matrix: Transform::default(),
            group: Some(TransparencyGroup {
                isolated: false,
                knockout: false,
            }),
        },
        resources: Some(pdf_object_reader::ObjectHandle::from(
            graphics_state_resource(ExternalGraphicsState {
                non_stroking_alpha: Some(AlphaConstant::new(1.0)),
                blend_mode: Some(BlendMode::Normal),
                ..Default::default()
            }),
        )),
        structure_key: None,
        content_stream: content_stream(b"/GS0 gs 0 0 5 5 re f"),
    };
    let mut resources = graphics_state_resource(ExternalGraphicsState {
        non_stroking_alpha: Some(AlphaConstant::new(0.5)),
        blend_mode: Some(BlendMode::Screen),
        ..Default::default()
    });
    resources.xobjects = HashMap::from([(
        PdfName::from(b"Fm0"),
        pdf_object_reader::ObjectHandle::from(Resource::from(group)),
    )]);
    let stream = content_stream(b"/GS0 gs /Fm0 Do");

    let recording = render(&stream, &Arc::new(resources)).expect("group should render");

    let observer = replay(&recording);
    assert_eq!(observer.group_layers, vec![(0.5, Some(BlendMode::Screen))]);
    assert_eq!(observer.begin_mask_count, 0);
    let alphas: Vec<f32> = observer.fill_colors.iter().map(|color| color.a).collect();
    assert_eq!(alphas, vec![1.0]);
}

#[test]
fn isolated_transparency_group_paints_its_blend_modes_in_its_own_layer() {
    // SoftLight inside an isolated group blends with a transparent backdrop, not the page.
    let group = FormXObject {
        attributes: FormAttributes {
            bbox: None,
            matrix: Transform::default(),
            group: Some(TransparencyGroup {
                isolated: true,
                knockout: false,
            }),
        },
        resources: Some(pdf_object_reader::ObjectHandle::from(
            graphics_state_resource(ExternalGraphicsState {
                blend_mode: Some(BlendMode::SoftLight),
                ..Default::default()
            }),
        )),
        structure_key: None,
        content_stream: content_stream(b"/GS0 gs 0 0 5 5 re f"),
    };
    let mut resources = graphics_state_resource(ExternalGraphicsState::default());
    resources.xobjects = HashMap::from([(
        PdfName::from(b"Fm0"),
        pdf_object_reader::ObjectHandle::from(Resource::from(group)),
    )]);
    let stream = content_stream(b"/Fm0 Do");

    let recording = render(&stream, &Arc::new(resources)).expect("group should render");

    let observer = replay(&recording);
    assert_eq!(observer.group_layers, vec![(1.0, None)]);
    assert_eq!(observer.fill_colors.len(), 1);
}

#[test]
fn fill_and_stroke_with_translucent_stroke_knocks_out_the_fill() {
    // `B` paints like a knockout group: the 75% stroke replaces the fill beneath it.
    let resources = graphics_state_resource(ExternalGraphicsState {
        stroking_alpha: Some(AlphaConstant::new(0.75)),
        ..Default::default()
    });
    let stream = content_stream(b"/GS0 gs 0 0 5 5 re B");

    let recording = render(&stream, &Arc::new(resources)).expect("path should render");

    let observer = replay(&recording);
    assert_eq!(observer.group_layers, vec![(1.0, None)]);
    assert_eq!(observer.knockout_strokes, 1);
    assert_eq!(observer.fill_colors.len(), 1);
    assert!(observer.stroke_styles.is_empty());
}
