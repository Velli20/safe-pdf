#![allow(clippy::expect_used, clippy::indexing_slicing)]

use std::hint::black_box;

use criterion::{Criterion, criterion_group, criterion_main};
use pdf_cmap::{PdfCMap, Type0EncodingCMap};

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
    c.bench_function("resolve/UniJIS-UCS2-V", |b| {
        b.iter(|| Type0EncodingCMap::from_name(black_box(b"UniJIS-UCS2-V")).expect("resolve"));
    });
}

criterion_group!(benches, predefined_lookup);
criterion_main!(benches);
