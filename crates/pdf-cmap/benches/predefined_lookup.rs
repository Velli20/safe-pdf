#![allow(
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects
)]

use std::hint::black_box;

use criterion::{Criterion, criterion_group, criterion_main};
use pdf_cmap::{Cid, PdfCMap, Type0EncodingCMap, predefined::PredefinedCMap};

/// UCS-2 big-endian codes for the CJK Unified Ideographs block.
fn ucs2_text() -> Vec<u8> {
    (0x4E00_u16..=0x9FFF).flat_map(u16::to_be_bytes).collect()
}

/// Shift-JIS double-byte codes for every lead and trail byte, with ASCII between rows.
fn shift_jis_text() -> Vec<u8> {
    (0x81_u8..=0x9F)
        .chain(0xE0..=0xEF)
        .flat_map(|lead| {
            (0x40_u8..=0xFC)
                .filter(|&trail| trail != 0x7F)
                .flat_map(move |trail| [lead, trail])
                .chain(*b"abc ")
        })
        .collect()
}

/// An embedded CMap like a subset font's: scattered two-byte `cidchar` codes and short ranges.
fn embedded_cmap() -> Vec<u8> {
    let codes = (0..4096_u32).map(|index| index.wrapping_mul(7919) % 0xFFFF);
    let chars: String = codes
        .enumerate()
        .map(|(cid, code)| format!("<{code:04X}> {}\n", cid + 1))
        .collect();
    let ranges: String = (0..64_u32)
        .map(|index| {
            let start = 0x4E00 + index * 32;
            format!("<{start:04X}> <{:04X}> {}\n", start + 15, 5000 + index * 16)
        })
        .collect();
    format!(
        "begincmap\n1 begincodespacerange\n<0000> <FFFF>\nendcodespacerange\n\
         4096 begincidchar\n{chars}endcidchar\n64 begincidrange\n{ranges}endcidrange\nendcmap\n"
    )
    .into_bytes()
}

/// Two-byte codes cycling through the embedded CMap's mapped and unmapped codes.
fn embedded_text() -> Vec<u8> {
    (0..16_384_u32)
        .map(|index| index.wrapping_mul(7919) % 0xFFFF)
        .chain(0x4E00..0x5600)
        .flat_map(|code| u16::try_from(code).expect("two-byte code").to_be_bytes())
        .collect()
}

/// Decodes all of `text`, returning the sum of the CIDs.
fn decode_all(cmap: &Type0EncodingCMap, mut text: &[u8]) -> u32 {
    let mut sum = 0_u32;
    while let Some(mapping) = cmap.decode_next(text).expect("decode") {
        sum = sum.wrapping_add(mapping.cid.0);
        text = &text[usize::from(mapping.source.byte_len())..];
    }
    sum
}

fn predefined_lookup(c: &mut Criterion) {
    let cases = [
        ("UniJIS-UCS2-H", ucs2_text()),
        ("UniJIS-UCS2-V", ucs2_text()),
        ("90ms-RKSJ-H", shift_jis_text()),
    ];
    for (name, text) in &cases {
        let cmap = Type0EncodingCMap::from_name(name.as_bytes()).expect("predefined CMap");
        c.bench_function(&format!("decode/{name}"), |b| {
            b.iter(|| decode_all(&cmap, black_box(text)));
        });
    }
    let embedded = Type0EncodingCMap::from_bytes(&embedded_cmap()).expect("embedded CMap");
    let text = embedded_text();
    c.bench_function("decode/embedded", |b| {
        b.iter(|| decode_all(&embedded, black_box(&text)));
    });
    c.bench_function("resolve/UniJIS-UCS2-V", |b| {
        b.iter(|| Type0EncodingCMap::from_name(black_box(b"UniJIS-UCS2-V")).expect("resolve"));
    });
    c.bench_function("cid_to_unicode/build", |b| {
        b.iter(|| {
            let map = PredefinedCMap::from_name(black_box(b"UniJIS-UCS2-HW-H"))
                .expect("resolve")
                .expect("known")
                .cid_to_unicode();
            black_box(&map);
        });
    });
    let map = PredefinedCMap::from_name(black_box(b"UniJIS-UCS2-HW-H"))
        .expect("resolve")
        .expect("known")
        .cid_to_unicode();
    c.bench_function("cid_to_unicode/lookup", |b| {
        b.iter(|| {
            (0..=23_059_u32)
                .filter_map(|cid| map.get(Cid(cid)))
                .fold(0_u32, |sum, c| sum.wrapping_add(u32::from(c)))
        });
    });
}

criterion_group!(benches, predefined_lookup);
criterion_main!(benches);
