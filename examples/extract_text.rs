//! Prints the text of every page of a PDF.
//!
//! ```sh
//! cargo run --example extract_text -- file.pdf
//! ```

use pdf_document::reader::PdfReader;
use pdf_renderer::PdfRenderer;
use std::error::Error;

fn main() -> Result<(), Box<dyn Error>> {
    let path = std::env::args()
        .nth(1)
        .ok_or("usage: extract_text <file.pdf>")?;
    let document = PdfReader.read_from_bytes(std::fs::read(path)?, None)?;
    let renderer = PdfRenderer::new(document);

    for page_index in 0..renderer.document().page_count() {
        let size = renderer
            .page(page_index)?
            .page_size()
            .ok_or("page has no valid size")?;
        let recorded = renderer.render_page_to_recording(page_index, size.width, size.height)?;
        println!("--- page {} ---", page_index.saturating_add(1));
        println!("{}", recorded.text_layout().text());
    }
    Ok(())
}
