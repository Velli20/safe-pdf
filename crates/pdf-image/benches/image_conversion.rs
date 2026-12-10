#![allow(clippy::arithmetic_side_effects, clippy::expect_used)]

//! Decodes unfiltered image XObjects into render-ready images.

use std::collections::BTreeMap;
use std::hint::black_box;

use criterion::{Criterion, Throughput, criterion_group, criterion_main};
use pdf_graphics::{Image, PixelFormat};
use pdf_image::{PdfImage, SoftMask};
use pdf_object_reader::{
    EmptySource, ObjectReader, dictionary::Dictionary, object_variant::ObjectVariant,
    pdf_string::PdfString, stream::StreamObject, string_kind::StringKind,
};

const WIDTH: usize = 512;
const HEIGHT: usize = 512;
const NUM_PIXELS: usize = WIDTH * HEIGHT;
const NUM_PIXELS_U64: u64 = 262_144;

fn name(value: &[u8]) -> ObjectVariant {
    PdfString::from(value, StringKind::Name)
}

/// Reads an image XObject of `color_space` whose samples are `data`.
fn image(color_space: ObjectVariant, bits_per_component: i64, data: Vec<u8>) -> PdfImage {
    let width = i64::try_from(WIDTH).expect("width fits");
    let height = i64::try_from(HEIGHT).expect("height fits");
    let dictionary = Dictionary::from_iter(BTreeMap::from([
        (
            Vec::from(b"BitsPerComponent"),
            ObjectVariant::Integer(bits_per_component),
        ),
        (Vec::from(b"ColorSpace"), color_space),
        (Vec::from(b"Height"), ObjectVariant::Integer(height)),
        (Vec::from(b"Width"), ObjectVariant::Integer(width)),
    ]));
    ObjectReader::new(EmptySource)
        .read::<PdfImage>(&ObjectVariant::Stream(StreamObject::new(
            1, 0, dictionary, data,
        )))
        .expect("benchmark image should read")
}

fn benchmark_image_conversion(criterion: &mut Criterion) {
    let gray = image(name(b"DeviceGray"), 8, vec![0x80; NUM_PIXELS]);
    let gray_4bit = image(name(b"DeviceGray"), 4, vec![0x5A; NUM_PIXELS / 2]);
    let gray_16bit = image(name(b"DeviceGray"), 16, [0x80, 0x11].repeat(NUM_PIXELS));
    let rgb = image(name(b"DeviceRGB"), 8, [0x20, 0x80, 0xE0].repeat(NUM_PIXELS));
    let cmyk = image(
        name(b"DeviceCMYK"),
        8,
        [0x10, 0x40, 0x80, 0x20].repeat(NUM_PIXELS),
    );
    let tint = Dictionary::from_iter(BTreeMap::from([
        (
            Vec::from(b"C0"),
            ObjectVariant::Array(vec![ObjectVariant::Integer(0); 4].into()),
        ),
        (
            Vec::from(b"C1"),
            ObjectVariant::Array(
                vec![
                    ObjectVariant::Real(0.1),
                    ObjectVariant::Real(0.8),
                    ObjectVariant::Real(0.2),
                    ObjectVariant::Real(0.0),
                ]
                .into(),
            ),
        ),
        (
            Vec::from(b"Domain"),
            ObjectVariant::Array(vec![ObjectVariant::Integer(0), ObjectVariant::Integer(1)].into()),
        ),
        (Vec::from(b"FunctionType"), ObjectVariant::Integer(2)),
        (Vec::from(b"N"), ObjectVariant::Integer(1)),
    ]));
    let separation = image(
        ObjectVariant::Array(
            vec![
                name(b"Separation"),
                name(b"Spot"),
                name(b"DeviceCMYK"),
                ObjectVariant::Dictionary(tint),
            ]
            .into(),
        ),
        8,
        (0..=u8::MAX).cycle().take(NUM_PIXELS).collect(),
    );
    let indexed = image(
        ObjectVariant::Array(
            vec![
                name(b"Indexed"),
                name(b"DeviceRGB"),
                ObjectVariant::Integer(255),
                PdfString::from(
                    (0..=255u8).flat_map(|i| [i, !i, i / 2]).collect::<Vec<_>>(),
                    StringKind::Hexadecimal,
                ),
            ]
            .into(),
        ),
        8,
        (0..=u8::MAX).cycle().take(NUM_PIXELS).collect(),
    );
    let soft_mask = Image {
        data: vec![0xA0; NUM_PIXELS].into(),
        width: WIDTH,
        height: HEIGHT,
        pixel_format: PixelFormat::Gray8,
        interpolate: false,
    };
    let soft_mask = SoftMask {
        coverage: &soft_mask,
        matte: None,
    };

    let mut group = criterion.benchmark_group("image_conversion");
    group.throughput(Throughput::Elements(NUM_PIXELS_U64));
    let mut bench = |label: &str, image: &PdfImage, mask: Option<SoftMask<'_>>| {
        group.bench_function(label, |bencher| {
            bencher.iter(|| black_box(image.decode(mask).expect("benchmark image should decode")));
        });
    };
    bench("gray", &gray, None);
    bench("gray_with_soft_mask", &gray, Some(soft_mask));
    bench("gray_4bit", &gray_4bit, None);
    bench("gray_16bit", &gray_16bit, None);
    bench("rgb", &rgb, None);
    bench("cmyk", &cmyk, None);
    bench("indexed_rgb", &indexed, None);
    bench("separation", &separation, None);
    group.finish();
}

criterion_group!(benches, benchmark_image_conversion);
criterion_main!(benches);
