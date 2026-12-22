//! End-to-end integration tests for PDF writing, page extraction, document
//! merging, and round-trip reading/rendering through `safe_pdf`.

use safe_pdf::{
    Document, DocumentBuilder, DocumentInfo, Error, PageSize, Standard14Font, WriteError,
    WriterOptions, extract_pages, merge_documents,
};

#[test]
fn document_builder_multipage_roundtrip() {
    let mut builder = DocumentBuilder::new();
    builder.set_compress_streams(true);
    builder.set_info(DocumentInfo {
        title: Some("Safe-PDF Roundtrip".to_string()),
        author: Some("Safe-PDF Tests".to_string()),
        subject: Some("Writing and reading integration".to_string()),
        keywords: Some("pdf, rust, safe-pdf".to_string()),
        creator: Some("safe-pdf-test".to_string()),
        producer: Some("safe-pdf".to_string()),
        ..DocumentInfo::default()
    });

    let helvetica = builder.add_standard_font(Standard14Font::Helvetica);
    let helvetica_bold = builder.add_standard_font(Standard14Font::HelveticaBold);
    let courier = builder.add_standard_font(Standard14Font::Courier);

    // 2x2 RGB image (red, green, blue, white)
    let rgb_pixels = [
        255, 0, 0, 0, 255, 0, //
        0, 0, 255, 255, 255, 255,
    ];
    let rgb_img = builder
        .add_image_rgb(2, 2, &rgb_pixels)
        .expect("RGB image should encode");

    // 2x2 RGBA image with varying alpha (produces a /SMask stream)
    let rgba_pixels = [
        255, 0, 0, 255, 0, 255, 0, 128, //
        0, 0, 255, 64, 255, 255, 0, 0,
    ];
    let rgba_img = builder
        .add_image_rgba(2, 2, &rgba_pixels)
        .expect("RGBA image should encode");

    // 2x2 Grayscale image
    let gray_pixels = [0, 85, 170, 255];
    let gray_img = builder
        .add_image_gray(2, 2, &gray_pixels)
        .expect("Grayscale image should encode");

    // Page 1: Letter portrait with title text, vector paths/fills/strokes, and RGB image
    builder.add_page(PageSize::LETTER, |page| {
        page.save_state()
            .set_fill_rgb(0.9, 0.95, 1.0)
            .set_stroke_rgb(0.1, 0.2, 0.6)
            .set_line_width(2.0)
            .rectangle(50.0, 600.0, 200.0, 80.0)
            .fill_and_stroke()
            .restore_state();

        page.save_state()
            .set_stroke_rgb(0.8, 0.1, 0.1)
            .set_line_width(1.5)
            .move_to(50.0, 550.0)
            .line_to(150.0, 580.0)
            .curve_to(180.0, 590.0, 220.0, 540.0, 260.0, 550.0)
            .stroke()
            .restore_state();

        page.begin_text()
            .set_font(helvetica_bold, 18.0)
            .move_text(60.0, 720.0)
            .show_text("Hello Safe-PDF")
            .end_text();

        page.draw_image(rgb_img, 300.0, 600.0, 64.0, 64.0);
    });

    // Page 2: A4 landscape with RGBA/SMask + Grayscale images and body text
    builder.add_page(PageSize::A4.landscape(), |page| {
        page.begin_text()
            .set_font(helvetica, 12.0)
            .move_text(72.0, 500.0)
            .show_text("Second page landscape")
            .end_text();

        page.begin_text()
            .set_font(courier, 10.0)
            .move_text(72.0, 470.0)
            .show_text("Monospace line")
            .end_text();

        page.draw_image(rgba_img, 72.0, 300.0, 80.0, 80.0);
        page.draw_image(gray_img, 200.0, 300.0, 80.0, 80.0);
    });

    // Page 3: Custom size with simple filled triangle and text
    let custom_size = PageSize::new(300.0, 400.0);
    builder.add_page(custom_size, |page| {
        page.set_fill_rgb(0.2, 0.7, 0.3)
            .move_to(50.0, 50.0)
            .line_to(250.0, 50.0)
            .line_to(150.0, 200.0)
            .close_path()
            .fill();

        page.begin_text()
            .set_fill_gray(0.0)
            .set_font(helvetica, 14.0)
            .move_text(40.0, 340.0)
            .show_text("Third custom page")
            .end_text();
    });

    let pdf_bytes = builder.finish().expect("PDF serialization should succeed");
    assert!(pdf_bytes.starts_with(b"%PDF-"));

    let doc = Document::open(pdf_bytes).expect("generated PDF should reopen cleanly");
    assert_eq!(doc.page_count(), 3);

    // Verify /Info metadata round-tripped
    let info = doc
        .renderer()
        .document()
        .info()
        .expect("trailer /Info dictionary should be present");
    assert!(info.get(b"Title").is_some());
    assert!(info.get(b"Author").is_some());
    assert!(info.get(b"Subject").is_some());
    assert!(info.get(b"Keywords").is_some());
    assert!(info.get(b"Creator").is_some());
    assert!(info.get(b"Producer").is_some());

    // Verify page 1 size and text
    let p0 = doc.page(0).expect("page 0 should exist");
    assert!((p0.size().width - PageSize::LETTER.width).abs() < 0.01);
    assert!((p0.size().height - PageSize::LETTER.height).abs() < 0.01);
    let p0_text = p0.text().expect("page 0 text should extract");
    assert!(
        p0_text.contains("Hello Safe-PDF"),
        "expected 'Hello Safe-PDF' in '{p0_text}'"
    );

    // Verify page 2 size (A4 landscape) and text
    let p1 = doc.page(1).expect("page 1 should exist");
    let a4_landscape = PageSize::A4.landscape();
    assert!((p1.size().width - a4_landscape.width).abs() < 0.01);
    assert!((p1.size().height - a4_landscape.height).abs() < 0.01);
    let p1_text = p1.text().expect("page 1 text should extract");
    assert!(
        p1_text.contains("Second page landscape"),
        "expected 'Second page landscape' in '{p1_text}'"
    );
    assert!(
        p1_text.contains("Monospace line"),
        "expected 'Monospace line' in '{p1_text}'"
    );

    // Verify page 3 custom size and text
    let p2 = doc.page(2).expect("page 2 should exist");
    assert!((p2.size().width - 300.0).abs() < 0.01);
    assert!((p2.size().height - 400.0).abs() < 0.01);
    let p2_text = p2.text().expect("page 2 text should extract");
    assert!(
        p2_text.contains("Third custom page"),
        "expected 'Third custom page' in '{p2_text}'"
    );
}

fn build_text_doc(labels: &[(&str, PageSize)]) -> Result<Vec<u8>, WriteError> {
    let mut builder = DocumentBuilder::new();
    let font = builder.add_standard_font(Standard14Font::Helvetica);
    for &(label, size) in labels {
        builder.add_page(size, |page| {
            page.begin_text()
                .set_font(font, 16.0)
                .move_text(36.0, size.height - 72.0)
                .show_text(label)
                .end_text();
        });
    }
    builder.finish()
}

#[test]
fn extract_pages_roundtrip() {
    let source_bytes = build_text_doc(&[
        ("Alpha Page Zero", PageSize::LETTER),
        ("Beta Page One", PageSize::A4),
        ("Gamma Page Two", PageSize::new(400.0, 500.0)),
    ])
    .expect("building fixture PDF should work");
    let source = Document::open(source_bytes).expect("source PDF should open");

    // Convenience method on safe_pdf::Document (reordering pages 2 and 0)
    let extracted_bytes = source
        .extract_pages(&[2, 0])
        .expect("Document::extract_pages should succeed");
    let extracted = Document::open(extracted_bytes).expect("extracted PDF should open");
    assert_eq!(extracted.page_count(), 2);

    let e0 = extracted.page(0).expect("extracted page 0");
    assert!((e0.size().width - 400.0).abs() < 0.01);
    assert!((e0.size().height - 500.0).abs() < 0.01);
    assert!(e0.text().expect("e0 text").contains("Gamma Page Two"));

    let e1 = extracted.page(1).expect("extracted page 1");
    assert!((e1.size().width - PageSize::LETTER.width).abs() < 0.01);
    assert!((e1.size().height - PageSize::LETTER.height).abs() < 0.01);
    assert!(e1.text().expect("e1 text").contains("Alpha Page Zero"));

    // Free function re-export with explicit WriterOptions
    let extracted_free =
        extract_pages(source.renderer().document(), &[1], WriterOptions::default())
            .expect("extract_pages free function should succeed");
    let single = Document::open(extracted_free).expect("single-page PDF should open");
    assert_eq!(single.page_count(), 1);
    assert!(
        single
            .page(0)
            .expect("page 0")
            .text()
            .expect("text")
            .contains("Beta Page One")
    );

    // Out-of-bounds page index maps cleanly to safe_pdf::Error::Write
    let err = source
        .extract_pages(&[99])
        .expect_err("out-of-bounds page index must fail");
    assert!(matches!(err, Error::Write(_)));
}

#[test]
fn merge_documents_roundtrip() {
    let doc_a = Document::open(
        build_text_doc(&[
            ("DocA Page 1", PageSize::LETTER),
            ("DocA Page 2", PageSize::A5),
        ])
        .expect("building doc_a should work"),
    )
    .expect("doc_a should open");

    let doc_b = Document::open(
        build_text_doc(&[("DocB Page 1", PageSize::A4)]).expect("building doc_b should work"),
    )
    .expect("doc_b should open");

    // Convenience method Document::merge
    let merged_bytes = Document::merge(&[&doc_a, &doc_b]).expect("Document::merge should succeed");
    let merged = Document::open(merged_bytes).expect("merged PDF should open");
    assert_eq!(merged.page_count(), 3);

    assert!(
        merged
            .page(0)
            .expect("p0")
            .text()
            .expect("t0")
            .contains("DocA Page 1")
    );
    assert!(
        merged
            .page(1)
            .expect("p1")
            .text()
            .expect("t1")
            .contains("DocA Page 2")
    );
    assert!(
        merged
            .page(2)
            .expect("p2")
            .text()
            .expect("t2")
            .contains("DocB Page 1")
    );

    // Free function re-export merge_documents
    let merged_free = merge_documents(
        &[doc_b.renderer().document(), doc_a.renderer().document()],
        WriterOptions::default(),
    )
    .expect("merge_documents free function should succeed");
    let merged_rev = Document::open(merged_free).expect("reversed merged PDF should open");
    assert_eq!(merged_rev.page_count(), 3);
    assert!(
        merged_rev
            .page(0)
            .expect("p0")
            .text()
            .expect("t0")
            .contains("DocB Page 1")
    );
    assert!(
        merged_rev
            .page(1)
            .expect("p1")
            .text()
            .expect("t1")
            .contains("DocA Page 1")
    );
}

#[cfg(feature = "skia")]
#[test]
fn skia_rasterize_written_pdf() {
    let mut builder = DocumentBuilder::new();
    let font = builder.add_standard_font(Standard14Font::Helvetica);

    // 200x200 pt page: red rectangle centered at [50..150, 50..150], text near top
    builder.add_page(PageSize::new(200.0, 200.0), |page| {
        page.set_fill_rgb(1.0, 0.0, 0.0)
            .rectangle(50.0, 50.0, 100.0, 100.0)
            .fill();

        page.begin_text()
            .set_fill_rgb(0.0, 0.0, 0.0)
            .set_font(font, 14.0)
            .move_text(20.0, 170.0)
            .show_text("Skia Raster Test")
            .end_text();
    });

    let pdf_bytes = builder.finish().expect("PDF should serialize");
    let doc = Document::open(pdf_bytes).expect("PDF should reopen");
    let page = doc.page(0).expect("page 0 should exist");
    assert!(
        page.text()
            .expect("text should extract")
            .contains("Skia Raster Test")
    );

    let raster = page.rasterize(1.0).expect("rasterization should succeed");
    assert_eq!(raster.width(), 200);
    assert_eq!(raster.height(), 200);

    let rgba = raster.rgba().expect("RGBA readback should succeed");
    let pixel = |x: usize, y: usize| -> [u8; 4] {
        let offset = y.saturating_mul(200).saturating_add(x).saturating_mul(4);
        let slice = rgba
            .get(offset..offset.saturating_add(4))
            .expect("pixel coordinates should be in bounds");
        slice.try_into().expect("pixel slice has 4 RGBA bytes")
    };

    // Inside the red rectangle (50..150 in both PDF and pixel coordinates)
    assert_eq!(pixel(100, 100), [255, 0, 0, 255]);
    assert_eq!(pixel(60, 60), [255, 0, 0, 255]);
    assert_eq!(pixel(140, 140), [255, 0, 0, 255]);

    // Outside the rectangle and away from the text: pure white background
    assert_eq!(pixel(10, 10), [255, 255, 255, 255]);
    assert_eq!(pixel(190, 190), [255, 255, 255, 255]);
    assert_eq!(pixel(10, 190), [255, 255, 255, 255]);

    // PNG encoding also works
    let png = raster.png().expect("PNG encoding should succeed");
    assert!(png.starts_with(b"\x89PNG\r\n\x1a\n"));
}
