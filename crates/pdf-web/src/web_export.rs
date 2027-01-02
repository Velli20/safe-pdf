//! Export of browser documents to Markdown, Word (`.docx`), and plain page text.

use pdf_export::{DocumentBlocks, DocumentProperties, DocumentReader, ImageFormat};
use pdf_page_content::PageText;
use pdf_writer::DocumentMetadata;
use serde::{Deserialize, Serialize};
use wasm_bindgen::prelude::*;

use crate::{
    error::{WebError, WebResult},
    page_order::PageOrder,
    page_renderer::WebPageRenderer,
};

/// Options accepted by `WebDocument::export_markdown` and `WebDocument::export_word`.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct WebExportOptions {
    /// Zero-based indices of pages to export in current document order; all pages when omitted.
    pub pages: Option<Vec<usize>>,
    /// Folder prefix for Markdown image links (defaults to `""`).
    pub image_folder: Option<String>,
}

/// An exported image embedded alongside Markdown output.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct WebExportedImage {
    /// Filename referenced in the Markdown output (e.g. `image1.png`).
    pub name: String,
    /// MIME type (`"image/png"` or `"image/jpeg"`).
    pub mime: String,
    /// Standard Base64-encoded image bytes.
    pub data_base64: String,
}

/// Exported Markdown text and any extracted images.
#[wasm_bindgen]
pub struct WebMarkdownExport {
    markdown: String,
    images: Vec<WebExportedImage>,
}

impl WebMarkdownExport {
    /// Builds a Markdown export wrapper from `blocks` and `image_folder`.
    pub(crate) fn from_blocks(blocks: &DocumentBlocks, image_folder: &str) -> Self {
        let markdown = blocks.to_markdown(image_folder);
        let images = blocks
            .images
            .iter()
            .enumerate()
            .map(|(index, image)| {
                let mime = match image.format {
                    ImageFormat::Jpeg => "image/jpeg",
                    ImageFormat::Png => "image/png",
                };
                WebExportedImage {
                    name: image.file_name(index),
                    mime: mime.to_owned(),
                    data_base64: encode_base64(&image.data),
                }
            })
            .collect();
        Self { markdown, images }
    }

    /// Returns the extracted images slice for Rust callers and tests.
    pub fn images(&self) -> &[WebExportedImage] {
        &self.images
    }
}

#[wasm_bindgen]
impl WebMarkdownExport {
    /// Returns the generated GitHub Flavored Markdown text.
    pub fn markdown(&self) -> String {
        self.markdown.clone()
    }

    /// Returns the extracted images as a JSON array of `{ name, mime, data_base64 }`.
    pub fn images_json(&self) -> Result<String, JsError> {
        serde_json::to_string(&self.images).map_err(|err| JsError::new(&err.to_string()))
    }
}

impl WebExportOptions {
    /// Decodes export options from an optional JSON string.
    ///
    /// # Errors
    /// Fails when the provided JSON is malformed.
    pub fn from_json(json: Option<&str>) -> WebResult<Self> {
        match json {
            None => Ok(Self::default()),
            Some(text) if text.trim().is_empty() => Ok(Self::default()),
            Some(text) => Ok(serde_json::from_str(text)?),
        }
    }
}

/// Reads the requested pages of `renderer` (in `order`) into [`DocumentBlocks`].
pub(crate) fn read_document_blocks(
    renderer: &WebPageRenderer,
    order: &PageOrder,
    metadata: Option<DocumentMetadata>,
    options: &WebExportOptions,
) -> WebResult<DocumentBlocks> {
    let numbers = order.numbers();
    let indices: Vec<usize> = match &options.pages {
        Some(pages) if !pages.is_empty() => pages.clone(),
        _ => (0..numbers.len()).collect(),
    };
    let mut reader = DocumentReader::default();
    for index in indices {
        let page_number = *numbers
            .get(index)
            .ok_or(WebError::InvalidInput("page index out of range"))?;
        renderer.add_page_to_export(page_number, &mut reader)?;
    }
    let metadata = metadata.unwrap_or_default();
    Ok(reader.finish(DocumentProperties {
        title: metadata.title,
        authors: metadata.authors,
        language: metadata.language,
    }))
}

/// Formats the lines of `page_text` as plain Unicode text separated by newlines.
pub(crate) fn plain_page_text(page_text: &PageText) -> String {
    let mut output = String::new();
    for (line_index, line) in page_text.word_lines().into_iter().enumerate() {
        if line_index > 0 {
            output.push('\n');
        }
        let mut first = true;
        for word in line.words {
            if !first && word.follows_space {
                output.push(' ');
            }
            output.push_str(&word.text);
            first = false;
        }
    }
    output
}

/// Standard RFC 4648 Base64 alphabet.
const BASE64_ALPHABET: &[u8; 64] =
    b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// Encodes `bytes` into standard Base64 with `=` padding.
pub(crate) fn encode_base64(bytes: &[u8]) -> String {
    let capacity = bytes.len().div_ceil(3).saturating_mul(4);
    let mut out = String::with_capacity(capacity);
    let lookup = |idx: u8| -> char {
        BASE64_ALPHABET
            .get(usize::from(idx))
            .copied()
            .map(char::from)
            .unwrap_or('A')
    };
    for chunk in bytes.chunks(3) {
        let b0 = chunk.first().copied().unwrap_or(0);
        let b1 = chunk.get(1).copied().unwrap_or(0);
        let b2 = chunk.get(2).copied().unwrap_or(0);
        out.push(lookup(b0 >> 2));
        out.push(lookup(((b0 & 0x03) << 4) | (b1 >> 4)));
        if chunk.len() > 1 {
            out.push(lookup(((b1 & 0x0F) << 2) | (b2 >> 6)));
        } else {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(lookup(b2 & 0x3F));
        } else {
            out.push('=');
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_matches_rfc4648_vectors() {
        assert_eq!(encode_base64(b""), "");
        assert_eq!(encode_base64(b"f"), "Zg==");
        assert_eq!(encode_base64(b"fo"), "Zm8=");
        assert_eq!(encode_base64(b"foo"), "Zm9v");
        assert_eq!(encode_base64(b"foob"), "Zm9vYg==");
        assert_eq!(encode_base64(b"fooba"), "Zm9vYmE=");
        assert_eq!(encode_base64(b"foobar"), "Zm9vYmFy");
    }

    #[test]
    fn markdown_word_and_plain_text_export_round_trip() {
        use crate::web_create::create_pdf_from_markdown_inner;
        use pdf_object_reader::BoxedError;
        use pdf_renderer::PdfRenderer;
        use pdf_writer::EntropySource;
        use std::sync::Arc;

        struct FixedEntropy;
        impl EntropySource for FixedEntropy {
            fn fill(&mut self, buffer: &mut [u8]) -> Result<(), BoxedError> {
                for (i, byte) in buffer.iter_mut().enumerate() {
                    *byte = u8::try_from(i % 251).unwrap_or(0);
                }
                Ok(())
            }
        }

        let pdf_bytes = create_pdf_from_markdown_inner(
            "# Studio Overview\n\nSafe-PDF exports to Markdown and Word directly in WebAssembly.\n",
            Some(r#"{"title":"Studio Overview"}"#),
            &mut FixedEntropy,
        )
        .unwrap();
        let doc = Arc::new(
            pdf_document::reader::PdfReader
                .read_from_bytes(pdf_bytes, None)
                .unwrap(),
        );
        let renderer = WebPageRenderer::new(PdfRenderer::new(Arc::clone(&doc)));
        let order = PageOrder::unchanged(1);
        let blocks =
            read_document_blocks(&renderer, &order, None, &WebExportOptions::default()).unwrap();
        let md = WebMarkdownExport::from_blocks(&blocks, "assets");
        assert!(md.markdown().contains("Studio Overview"));
        let docx = blocks.to_word().unwrap();
        assert!(docx.starts_with(b"PK"));
        let text = plain_page_text(&renderer.page_text(0).unwrap());
        assert!(text.contains("WebAssembly"));
    }
}
