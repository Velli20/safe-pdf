//! Renders one page of a PDF to a PNG file on the CPU, without opening a window.
//!
//! ```sh
//! cargo run --example render_png --features skia-core -- file.pdf out.png [page] [scale]
//! ```
//!
//! `page` is zero-based (default 0); `scale` is pixels per PDF point (default 2).

use pdf_document::reader::PdfReader;
use pdf_graphics_skia::skia_canvas_backend::SkiaCanvasBackend;
use pdf_renderer::PdfRenderer;
use skia_safe::{Color, EncodedImageFormat, surfaces};
use std::error::Error;

fn main() -> Result<(), Box<dyn Error>> {
    let mut args = std::env::args().skip(1);
    let usage = "usage: render_png <file.pdf> <out.png> [page] [scale]";
    let input = args.next().ok_or(usage)?;
    let output = args.next().ok_or(usage)?;
    let page_index: usize = args.next().map(|a| a.parse()).transpose()?.unwrap_or(0);
    let scale: f32 = args.next().map(|a| a.parse()).transpose()?.unwrap_or(2.0);

    let document = PdfReader.read_from_bytes(std::fs::read(input)?, None)?;
    let renderer = PdfRenderer::new(document);

    let size = renderer
        .page(page_index)?
        .page_size()
        .ok_or("page has no valid size")?;
    let width = pixels(size.width * scale);
    let height = pixels(size.height * scale);

    let mut surface = surfaces::raster_n32_premul((i32::from(width), i32::from(height)))
        .ok_or("cannot allocate raster surface")?;
    surface.canvas().clear(Color::WHITE);
    {
        let mut backend = SkiaCanvasBackend {
            surface: &mut surface,
            width: f32::from(width),
            height: f32::from(height),
        };
        renderer
            .render_page_to_recording(page_index, f32::from(width), f32::from(height))?
            .replay(&mut backend)?;
    }

    let png = surface
        .image_snapshot()
        .encode(None, EncodedImageFormat::PNG, None)
        .ok_or("PNG encoding failed")?;
    std::fs::write(&output, png.as_bytes())?;
    println!("wrote {output} ({width}x{height})");
    Ok(())
}

/// Rounds a device dimension up to whole pixels, within what a raster surface accepts.
fn pixels(value: f32) -> u16 {
    value.ceil().clamp(1.0, 16_384.0) as u16
}
