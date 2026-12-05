#![allow(clippy::expect_used)]

use std::{hint::black_box, path::PathBuf};

use bytes::Bytes;
use criterion::{Criterion, criterion_group, criterion_main};
use pdf_document::reader::PdfReader;

fn document_open(criterion: &mut Criterion) {
    let mut group = criterion.benchmark_group("document_open");
    group.sample_size(10);
    let path = std::env::var_os("SAFE_PDF_BENCH_PDF")
        .map(PathBuf::from)
        .expect("set SAFE_PDF_BENCH_PDF to a PDF file path");
    let input = Bytes::from(std::fs::read(&path).expect("configured PDF file should be readable"));
    group.bench_function("configured-pdf", |bencher| {
        bencher.iter(|| {
            let document = PdfReader
                .read_from_bytes(black_box(input.clone()), None)
                .expect("example document should open");
            black_box(document.page_count())
        });
    });
    group.finish();
}

criterion_group!(benches, document_open);
criterion_main!(benches);
