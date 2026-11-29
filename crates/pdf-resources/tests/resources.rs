use std::{collections::BTreeMap, sync::Arc};

use pdf_graphics::transform::Transform;
use pdf_object_collection::object_collection::ObjectCollection;
use pdf_object_reader::{
    EmptySource, dictionary::Dictionary, object_id::ObjectId, object_variant::ObjectVariant,
    stream::StreamObject,
};

use pdf_resources::{
    pattern::{Pattern, TilingPattern},
    resource::Resource,
    resources::Resources,
};
use pdf_shading::model::Shading;

fn object_id(number: usize) -> ObjectId {
    ObjectId {
        number,
        generation: 0,
    }
}

fn integer(value: i64) -> ObjectVariant {
    ObjectVariant::Integer(value)
}

fn real(value: f64) -> ObjectVariant {
    ObjectVariant::Real(value)
}

fn name(value: &str) -> ObjectVariant {
    pdf_object_reader::pdf_string::PdfString::from(
        value.as_bytes(),
        pdf_object_reader::string_kind::StringKind::Name,
    )
}

fn array(values: Vec<ObjectVariant>) -> ObjectVariant {
    ObjectVariant::Array(values.into())
}

fn type2_function(c0: Vec<ObjectVariant>, c1: Vec<ObjectVariant>) -> ObjectVariant {
    ObjectVariant::Dictionary(Dictionary::from_iter(BTreeMap::from([
        (Vec::from(b"FunctionType"), integer(2)),
        (Vec::from(b"Domain"), array(vec![real(0.0), real(1.0)])),
        (Vec::from(b"C0"), array(c0)),
        (Vec::from(b"C1"), array(c1)),
        (Vec::from(b"N"), real(1.0)),
    ])))
}

fn inline_axial_shading() -> ObjectVariant {
    ObjectVariant::Dictionary(Dictionary::from_iter(BTreeMap::from([
        (Vec::from(b"ShadingType"), integer(2)),
        (Vec::from(b"ColorSpace"), name("DeviceRGB")),
        (
            Vec::from(b"Coords"),
            array(vec![real(0.0), real(0.0), real(1.0), real(1.0)]),
        ),
        (
            Vec::from(b"Function"),
            type2_function(
                vec![real(0.0), real(0.0), real(0.0)],
                vec![real(1.0), real(1.0), real(1.0)],
            ),
        ),
    ])))
}

fn form_xobject_stream(object_number: usize, data: &[u8]) -> ObjectVariant {
    let dictionary = Dictionary::from_iter(BTreeMap::from([
        (
            Vec::from(b"Subtype"),
            pdf_object_reader::pdf_string::PdfString::from(
                b"Form",
                pdf_object_reader::string_kind::StringKind::Name,
            ),
        ),
        (
            Vec::from(b"BBox"),
            ObjectVariant::Array(
                vec![integer(0.into()), integer(0), integer(10), integer(10)].into(),
            ),
        ),
    ]));

    ObjectVariant::Stream(StreamObject::new(
        object_number,
        0,
        dictionary,
        data.to_vec(),
    ))
}

fn recursive_form_xobject_stream(
    object_number: usize,
    nested_name: &str,
    nested_object_number: usize,
    data: &[u8],
) -> ObjectVariant {
    let dictionary = Dictionary::from_iter(BTreeMap::from([
        (
            Vec::from(b"Subtype"),
            pdf_object_reader::pdf_string::PdfString::from(
                b"Form",
                pdf_object_reader::string_kind::StringKind::Name,
            ),
        ),
        (
            Vec::from(b"BBox"),
            ObjectVariant::Array(
                vec![integer(0.into()), integer(0), integer(10), integer(10)].into(),
            ),
        ),
        (
            Vec::from(b"Resources"),
            ObjectVariant::Dictionary(Dictionary::from_iter(BTreeMap::from([(
                Vec::from(b"XObject"),
                ObjectVariant::Dictionary(Dictionary::from_iter(BTreeMap::from([(
                    Vec::from(nested_name.as_bytes()),
                    ObjectVariant::Reference(pdf_object_reader::object_id::ObjectId::new(
                        nested_object_number,
                        0,
                    )),
                )]))),
            )]))),
        ),
    ]));

    ObjectVariant::Stream(StreamObject::new(
        object_number,
        0,
        dictionary,
        data.to_vec(),
    ))
}

fn xobject_resources(entries: Vec<(&str, ObjectVariant)>) -> Dictionary {
    let xobjects = entries
        .into_iter()
        .map(|(name, value)| (Vec::from(name.as_bytes()), value))
        .collect::<BTreeMap<_, _>>();

    Dictionary::from_iter(BTreeMap::from([(
        Vec::from(b"Resources"),
        ObjectVariant::Dictionary(Dictionary::from_iter(BTreeMap::from([(
            Vec::from(b"XObject"),
            ObjectVariant::Dictionary(Dictionary::from_iter(xobjects)),
        )]))),
    )]))
}

fn page_resources(entries: Vec<(&str, ObjectVariant)>) -> Dictionary {
    let shading_entries = entries
        .into_iter()
        .map(|(name, value)| (Vec::from(name.as_bytes()), value))
        .collect::<BTreeMap<_, _>>();

    Dictionary::from_iter(BTreeMap::from([(
        Vec::from(b"Resources"),
        ObjectVariant::Dictionary(Dictionary::from_iter(BTreeMap::from([(
            Vec::from(b"Shading"),
            ObjectVariant::Dictionary(Dictionary::from_iter(shading_entries)),
        )]))),
    )]))
}

fn type3_char_proc(data: &[u8]) -> ObjectVariant {
    ObjectVariant::Stream(StreamObject::new(
        0,
        0,
        Dictionary::default(),
        data.to_vec(),
    ))
}

fn self_referential_type3_font(object_number: usize) -> Dictionary {
    Dictionary::from_iter(BTreeMap::from([
        (Vec::from(b"Type"), name("Font")),
        (Vec::from(b"Subtype"), name("Type3")),
        (Vec::from(b"Name"), name("Self")),
        (
            Vec::from(b"FontBBox"),
            ObjectVariant::Array(
                vec![integer(0.into()), integer(0), integer(1000), integer(1000)].into(),
            ),
        ),
        (
            Vec::from(b"FontMatrix"),
            ObjectVariant::Array(
                vec![
                    real(0.001),
                    real(0.0),
                    real(0.0),
                    real(0.001),
                    real(0.0),
                    real(0.0),
                ]
                .into(),
            ),
        ),
        (
            Vec::from(b"CharProcs"),
            ObjectVariant::Dictionary(Dictionary::from_iter(BTreeMap::from([(
                Vec::from(b"A"),
                type3_char_proc(b"0 0 d0"),
            )]))),
        ),
        (
            Vec::from(b"Resources"),
            ObjectVariant::Dictionary(Dictionary::from_iter(BTreeMap::from([(
                Vec::from(b"Font"),
                ObjectVariant::Dictionary(Dictionary::from_iter(BTreeMap::from([(
                    Vec::from(b"Self"),
                    ObjectVariant::Reference(pdf_object_reader::object_id::ObjectId::new(
                        object_number,
                        0,
                    )),
                )]))),
            )]))),
        ),
    ]))
}

fn self_referential_tiling_pattern(object_number: usize) -> ObjectVariant {
    ObjectVariant::Stream(StreamObject::new(
        object_number,
        0,
        Dictionary::from_iter(BTreeMap::from([
            (Vec::from(b"PatternType"), integer(1)),
            (Vec::from(b"PaintType"), integer(1)),
            (Vec::from(b"TilingType"), integer(1)),
            (
                Vec::from(b"BBox"),
                ObjectVariant::Array(
                    vec![integer(0.into()), integer(0), integer(10), integer(10)].into(),
                ),
            ),
            (Vec::from(b"XStep"), real(10.0)),
            (Vec::from(b"YStep"), real(10.0)),
            (
                Vec::from(b"Resources"),
                ObjectVariant::Dictionary(Dictionary::from_iter(BTreeMap::from([(
                    Vec::from(b"Pattern"),
                    ObjectVariant::Dictionary(Dictionary::from_iter(BTreeMap::from([(
                        Vec::from(b"Self"),
                        ObjectVariant::Reference(pdf_object_reader::object_id::ObjectId::new(
                            object_number,
                            0,
                        )),
                    )]))),
                )]))),
            ),
        ])),
        b"q".to_vec(),
    ))
}

fn form_content_stream_id(xobject: &Resource) -> Option<usize> {
    match xobject {
        Resource::Form(form) => Some(form.get().ok()?.content_stream.id),
        _ => None,
    }
}

#[test]
fn cached_form_xobjects_keep_their_generated_ids() {
    let mut objects = ObjectCollection::default();
    for (number, data) in [
        (11, b"q".as_slice()),
        (12, b"Q".as_slice()),
        (13, b"q Q".as_slice()),
    ] {
        objects
            .insert(object_id(number), form_xobject_stream(number, data))
            .expect("form should insert");
    }
    let resources = xobject_resources(vec![
        ("SharedA", ObjectVariant::Reference(object_id(11))),
        ("SharedB", ObjectVariant::Reference(object_id(11))),
        ("Distinct", ObjectVariant::Reference(object_id(12))),
    ]);

    let reader = pdf_object_reader::ObjectReader::new(&objects);

    let parsed = reader
        .read_shared::<Resources>(resources.get(b"Resources").expect("resource entry"))
        .and_then(|handle| handle.get())
        .expect("xobjects should parse");

    let shared_a =
        form_content_stream_id(&parsed.xobject("SharedA").expect("SharedA should exist"))
            .expect("SharedA should be a form XObject");
    let shared_b =
        form_content_stream_id(&parsed.xobject("SharedB").expect("SharedB should exist"))
            .expect("SharedB should be a form XObject");
    let distinct_id =
        form_content_stream_id(&parsed.xobject("Distinct").expect("Distinct should exist"))
            .expect("Distinct should be a form XObject");

    assert_eq!(shared_b, shared_a);
    assert_ne!(distinct_id, shared_a);

    let parsed_again = reader
        .read_shared::<Resources>(resources.get(b"Resources").expect("resource entry"))
        .and_then(|handle| handle.get())
        .expect("cached xobjects should parse");
    let shared_again = form_content_stream_id(
        &parsed_again
            .xobject("SharedA")
            .expect("SharedA should exist"),
    )
    .expect("SharedA should be a form XObject");
    assert_eq!(shared_again, shared_a);

    let later_resources =
        xobject_resources(vec![("Later", ObjectVariant::Reference(object_id(13)))]);
    let later = reader
        .read_shared::<Resources>(later_resources.get(b"Resources").expect("resource entry"))
        .and_then(|handle| handle.get())
        .expect("later xobject should parse");
    let later_id = form_content_stream_id(&later.xobject("Later").expect("Later should exist"))
        .expect("Later should be a form XObject");

    assert_eq!(later_id, 2);
}

#[test]
fn form_resources_accept_an_indirect_stream_dictionary() {
    let nested_resources = ObjectVariant::Stream(StreamObject::new(
        15,
        0,
        Dictionary::from_iter(BTreeMap::from([
            (Vec::from(b"Subtype"), name("Form")),
            (
                Vec::from(b"BBox"),
                array(vec![integer(0), integer(0), integer(10), integer(10)]),
            ),
        ])),
        Vec::new(),
    ));
    let form = ObjectVariant::Stream(StreamObject::new(
        14,
        0,
        Dictionary::from_iter(BTreeMap::from([
            (Vec::from(b"Subtype"), name("Form")),
            (
                Vec::from(b"BBox"),
                array(vec![integer(0), integer(0), integer(10), integer(10)]),
            ),
            (
                Vec::from(b"Resources"),
                ObjectVariant::Reference(object_id(15)),
            ),
        ])),
        Vec::new(),
    ));
    let page = xobject_resources(vec![("Form", ObjectVariant::Reference(object_id(14)))]);

    let mut objects = ObjectCollection::default();
    objects
        .insert(object_id(14), form)
        .expect("form should insert");
    objects
        .insert(object_id(15), nested_resources)
        .expect("stream-backed resources should insert");

    let reader = pdf_object_reader::ObjectReader::new(&objects);
    let resources = reader
        .read_shared::<Resources>(page.get(b"Resources").expect("resource entry"))
        .and_then(|handle| handle.get())
        .expect("page resources should parse");
    let form = resources.xobject("Form");
    assert!(matches!(form.as_deref(), Some(Resource::Form(_))));
    let Some(Resource::Form(form)) = form.as_deref() else {
        return;
    };
    let form = form.get().expect("form should be published");
    let nested_resources = form
        .resources
        .as_ref()
        .expect("form should retain its resources")
        .get()
        .expect("stream-backed resources should be published");

    assert!(nested_resources.fonts.is_empty());
    assert!(nested_resources.xobjects.is_empty());
}

#[test]
fn dictionary_only_form_xobjects_are_loaded_as_empty_forms() {
    let page_dict = Dictionary::from_iter(BTreeMap::from([(
        Vec::from(b"Resources"),
        ObjectVariant::Reference(pdf_object_reader::object_id::ObjectId::new(100, 0)),
    )]));

    let resources_dict = Dictionary::from_iter(BTreeMap::from([(
        Vec::from(b"XObject"),
        ObjectVariant::Dictionary(Dictionary::from_iter(BTreeMap::from([(
            Vec::from(b"Meta6"),
            ObjectVariant::Reference(pdf_object_reader::object_id::ObjectId::new(101, 0)),
        )]))),
    )]));

    let form_dict = Dictionary::from_iter(BTreeMap::from([
        (
            Vec::from(b"Subtype"),
            pdf_object_reader::pdf_string::PdfString::from(
                b"Form",
                pdf_object_reader::string_kind::StringKind::Name,
            ),
        ),
        (
            Vec::from(b"BBox"),
            ObjectVariant::Array(
                vec![integer(10.into()), integer(20), integer(30), integer(40)].into(),
            ),
        ),
        (
            Vec::from(b"Matrix"),
            ObjectVariant::Array(
                vec![
                    real(2.0),
                    real(0.0),
                    real(0.0),
                    real(3.0),
                    real(4.0),
                    real(5.0),
                ]
                .into(),
            ),
        ),
    ]));

    let mut objects = ObjectCollection::default();
    objects
        .insert(object_id(100), ObjectVariant::Dictionary(resources_dict))
        .expect("resources dictionary should insert");
    objects
        .insert(object_id(101), ObjectVariant::Dictionary(form_dict))
        .expect("dictionary-only form should insert");

    let reader = pdf_object_reader::ObjectReader::new(&objects);

    let resources = reader
        .read_shared::<Resources>(page_dict.get(b"Resources").expect("resource entry"))
        .and_then(|handle| handle.get())
        .expect("resources should parse");

    let xobject = resources.xobject("Meta6");
    assert!(
        matches!(xobject.as_deref(), Some(Resource::Form(_))),
        "expected dictionary-only form xobject"
    );
    let Some(Resource::Form(form)) = xobject.as_deref() else {
        return;
    };
    let form = form.get().expect("published form");

    let bbox = form.bbox.expect("form bbox should be present");
    assert_eq!(bbox.left, 10.0);
    assert_eq!(bbox.top, 20.0);
    assert_eq!(bbox.right, 30.0);
    assert_eq!(bbox.bottom, 40.0);
    assert_eq!(
        form.matrix,
        Some(Transform::from_row(2.0, 0.0, 0.0, 3.0, 4.0, 5.0))
    );
    assert_eq!(form.content_stream.id, 0);
    assert!(form.content_stream.operators.is_empty());
}

#[test]
fn inline_shading_resource_without_object_number_parses() {
    let page_dict = page_resources(vec![("Inline", inline_axial_shading())]);

    let reader = pdf_object_reader::ObjectReader::new(EmptySource);

    let resources = reader
        .read_shared::<Resources>(page_dict.get(b"Resources").expect("resource entry"))
        .and_then(|handle| handle.get())
        .expect("inline shading resources should parse");

    assert!(
        matches!(
            resources.shading("Inline").as_deref(),
            Some(Shading::Axial { .. })
        ),
        "expected the inline shading dictionary to parse as an axial shading"
    );
}

#[test]
fn cyclic_form_resources_resolve_lazily_without_recursing_forever() {
    let xobject_entries = BTreeMap::from([(
        Vec::from(b"Self"),
        ObjectVariant::Reference(pdf_object_reader::object_id::ObjectId::new(11, 0)),
    )]);
    let resource_dict = Dictionary::from_iter(BTreeMap::from([(
        Vec::from(b"XObject"),
        ObjectVariant::Dictionary(Dictionary::from_iter(xobject_entries)),
    )]));

    let form_dict = Dictionary::from_iter(BTreeMap::from([
        (
            Vec::from(b"Subtype"),
            pdf_object_reader::pdf_string::PdfString::from(
                b"Form",
                pdf_object_reader::string_kind::StringKind::Name,
            ),
        ),
        (
            Vec::from(b"BBox"),
            ObjectVariant::Array(
                vec![integer(0.into()), integer(0), integer(10), integer(10)].into(),
            ),
        ),
        (
            Vec::from(b"Resources"),
            ObjectVariant::Reference(pdf_object_reader::object_id::ObjectId::new(10, 0)),
        ),
    ]));

    let page_dict = Dictionary::from_iter(BTreeMap::from([(
        Vec::from(b"Resources"),
        ObjectVariant::Reference(pdf_object_reader::object_id::ObjectId::new(10, 0)),
    )]));

    let mut objects = ObjectCollection::default();
    objects
        .insert(object_id(10), ObjectVariant::Dictionary(resource_dict))
        .expect("resource dictionary should insert");
    objects
        .insert(
            object_id(11),
            ObjectVariant::Stream(StreamObject::new(11, 0, form_dict, b"q".to_vec())),
        )
        .expect("form xobject should insert");

    let reader = pdf_object_reader::ObjectReader::new(&objects);

    let resources = reader
        .read_shared::<Resources>(page_dict.get(b"Resources").expect("resource entry"))
        .and_then(|handle| handle.get())
        .expect("cyclic resources should parse");

    let cached_resources = reader
        .read_shared::<Resources>(page_dict.get(b"Resources").expect("resource entry"))
        .and_then(|handle| handle.get())
        .expect("cached resources should parse");
    assert!(Arc::ptr_eq(&resources, &cached_resources));

    let form = resources.xobject("Self");
    assert!(
        matches!(form.as_deref(), Some(Resource::Form(_))),
        "expected the self-referential form xobject to be parsed"
    );
    let Some(Resource::Form(form)) = form.as_deref() else {
        return;
    };
    let form = form.get().expect("published form");

    let nested_resources = form
        .resources
        .as_ref()
        .expect("recursive /Resources reference should stay available")
        .get()
        .expect("published resources");
    let nested_form = nested_resources
        .xobject("Self")
        .expect("recursive lookup should resolve the same form");
    assert!(
        matches!(nested_form.as_ref(), Resource::Form(_)),
        "expected the recursive lookup to resolve the cached form xobject"
    );
    let Resource::Form(nested_form) = nested_form.as_ref() else {
        return;
    };
    let nested_form = nested_form.get().expect("published form");

    assert!(
        nested_form.resources.is_some(),
        "lazy recursive /Resources links should remain available after the cycle resolves"
    );
    assert_eq!(
        nested_form.content_stream.id, form.content_stream.id,
        "recursive /Resources lookups should resolve to the cached form xobject"
    );
}

#[test]
fn mutually_recursive_form_xobjects_resolve_lazily() {
    let page_dict = Dictionary::from_iter(BTreeMap::from([(
        Vec::from(b"Resources"),
        ObjectVariant::Dictionary(Dictionary::from_iter(BTreeMap::from([(
            Vec::from(b"XObject"),
            ObjectVariant::Dictionary(Dictionary::from_iter(BTreeMap::from([(
                Vec::from(b"First"),
                ObjectVariant::Reference(pdf_object_reader::object_id::ObjectId::new(6, 0)),
            )]))),
        )]))),
    )]));

    let mut objects = ObjectCollection::default();
    objects
        .insert(
            object_id(6),
            recursive_form_xobject_stream(6, "Next", 8, b"/Next Do"),
        )
        .expect("first form should insert");
    objects
        .insert(
            object_id(8),
            recursive_form_xobject_stream(8, "Back", 6, b"/Back Do"),
        )
        .expect("second form should insert");

    let reader = pdf_object_reader::ObjectReader::new(&objects);
    let resources = reader
        .read_shared::<Resources>(page_dict.get(b"Resources").expect("resource entry"))
        .and_then(|handle| handle.get())
        .expect("mutually recursive forms should parse");

    let first = resources.xobject("First");
    assert!(matches!(first.as_deref(), Some(Resource::Form(_))));
    let Some(Resource::Form(first)) = first.as_deref() else {
        return;
    };
    let first = first.get().expect("published form");
    let second = first
        .resources
        .as_ref()
        .and_then(|nested| nested.get().ok()?.xobject("Next"));
    assert!(matches!(second.as_deref(), Some(Resource::Form(_))));
    let Some(Resource::Form(second)) = second.as_deref() else {
        return;
    };
    let second = second.get().expect("published form");
    let back_to_first = second
        .resources
        .as_ref()
        .and_then(|nested| nested.get().ok()?.xobject("Back"));
    assert!(matches!(back_to_first.as_deref(), Some(Resource::Form(_))));
    let Some(Resource::Form(back_to_first)) = back_to_first.as_deref() else {
        return;
    };
    let back_to_first = back_to_first.get().expect("published form");

    assert_eq!(back_to_first.content_stream.id, first.content_stream.id);
}

#[test]
fn self_referential_font_resources_resolve_lazily() {
    let page_dict = Dictionary::from_iter(BTreeMap::from([(
        Vec::from(b"Resources"),
        ObjectVariant::Dictionary(Dictionary::from_iter(BTreeMap::from([(
            Vec::from(b"Font"),
            ObjectVariant::Dictionary(Dictionary::from_iter(BTreeMap::from([(
                Vec::from(b"Self"),
                ObjectVariant::Reference(pdf_object_reader::object_id::ObjectId::new(21, 0)),
            )]))),
        )]))),
    )]));

    let mut objects = ObjectCollection::default();
    objects
        .insert(
            object_id(21),
            ObjectVariant::Dictionary(self_referential_type3_font(21)),
        )
        .expect("font should insert");

    let reader = pdf_object_reader::ObjectReader::new(&objects);

    let resources = reader
        .read_shared::<Resources>(page_dict.get(b"Resources").expect("resource entry"))
        .and_then(|handle| handle.get())
        .expect("resources should parse");

    let (font, nested_resources) = resources.font("Self").expect("font should resolve");
    assert!(
        font.is_type3(),
        "expected the self-referential font to stay usable"
    );

    let nested_resources = nested_resources.expect("nested font resources should resolve");
    let (nested_font, nested_again) = nested_resources
        .font("Self")
        .expect("lazy nested font lookup should resolve");

    assert!(
        nested_font.is_type3(),
        "expected the nested self-reference to resolve to the same font type"
    );

    let nested_again = nested_again.expect("recursive nested resources should stay accessible");
    assert!(
        Arc::ptr_eq(&nested_resources, &nested_again),
        "lazy font resolution should preserve the recursive resource graph"
    );
}

#[test]
fn fallback_fonts_do_not_read_nested_type3_resources() {
    let malformed_type3 = ObjectVariant::Dictionary(Dictionary::from_iter(BTreeMap::from([
        (
            Vec::from(b"Subtype"),
            pdf_object_reader::pdf_string::PdfString::from(
                b"Type3",
                pdf_object_reader::string_kind::StringKind::Name,
            ),
        ),
        (Vec::from(b"Resources"), ObjectVariant::Integer(1)),
    ])));
    let page_dict = Dictionary::from_iter(BTreeMap::from([(
        Vec::from(b"Resources"),
        ObjectVariant::Dictionary(Dictionary::from_iter(BTreeMap::from([(
            Vec::from(b"Font"),
            ObjectVariant::Dictionary(Dictionary::from_iter(BTreeMap::from([(
                Vec::from(b"F1"),
                malformed_type3,
            )]))),
        )]))),
    )]));

    let reader = pdf_object_reader::ObjectReader::new(EmptySource);

    let resources = reader
        .read_shared::<Resources>(page_dict.get(b"Resources").expect("resource entry"))
        .and_then(|handle| handle.get())
        .expect("fallback font resources should parse");
    let (font, nested_resources) = resources.font("F1").expect("font should resolve");

    assert!(font.as_standard14().is_some());
    assert!(nested_resources.is_none());
}

#[test]
fn self_referential_pattern_resources_resolve_lazily() {
    let page_dict = Dictionary::from_iter(BTreeMap::from([(
        Vec::from(b"Resources"),
        ObjectVariant::Dictionary(Dictionary::from_iter(BTreeMap::from([(
            Vec::from(b"Pattern"),
            ObjectVariant::Dictionary(Dictionary::from_iter(BTreeMap::from([(
                Vec::from(b"Self"),
                ObjectVariant::Reference(pdf_object_reader::object_id::ObjectId::new(31, 0)),
            )]))),
        )]))),
    )]));

    let mut objects = ObjectCollection::default();
    objects
        .insert(object_id(31), self_referential_tiling_pattern(31))
        .expect("pattern should insert");

    let reader = pdf_object_reader::ObjectReader::new(&objects);

    let resources = reader
        .read_shared::<Resources>(page_dict.get(b"Resources").expect("resource entry"))
        .and_then(|handle| handle.get())
        .expect("resources should parse");

    let pattern = resources.pattern("Self").expect("pattern should resolve");
    assert!(
        matches!(pattern.as_ref(), Pattern::Tiling(_)),
        "expected the self-referential pattern to stay usable"
    );

    let Pattern::Tiling(TilingPattern {
        resources: nested_resources,
        ..
    }) = pattern.as_ref()
    else {
        return;
    };

    let nested_pattern = nested_resources
        .get()
        .expect("published pattern resources")
        .pattern("Self")
        .expect("lazy nested pattern lookup should resolve");

    assert!(
        matches!(nested_pattern.as_ref(), Pattern::Tiling(_)),
        "expected the nested self-reference to resolve to the same pattern type"
    );
    assert!(
        Arc::ptr_eq(&pattern, &nested_pattern),
        "lazy pattern resolution should preserve the recursive resource graph"
    );
}
