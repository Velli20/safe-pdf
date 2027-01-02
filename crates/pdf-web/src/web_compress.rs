//! Compression and file-size optimization for browser documents.

use num_traits::ToPrimitive;
use pdf_writer::{
    CompressionLevel, DocumentEditor, EntropySource, SaveOptions, SizeReduction, SizeReport,
};
use serde::{Deserialize, Serialize};
use wasm_bindgen::prelude::*;

use crate::error::{WebError, WebResult};

/// Preset controlling image downsampling and stream compression tradeoffs.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WebCompressionPreset {
    /// High fidelity: 300 DPI, JPEG quality 90, lossless images preserved.
    High,
    /// Balanced quality and size: 150 DPI, JPEG quality 80, lossless images preserved.
    #[default]
    Balanced,
    /// Smallest file size: 96 DPI, JPEG quality 60, allows lossy JPEG re-encoding.
    Smallest,
}

/// Options accepted by `WebDocument::save_compressed` as JSON.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct WebCompressOptions {
    /// Compression preset (`"high"`, `"balanced"`, or `"smallest"`).
    pub preset: Option<WebCompressionPreset>,
    /// Maximum image resolution in pixels per inch.
    pub max_dpi: Option<f32>,
    /// JPEG quality from 1 to 100.
    pub jpeg_quality: Option<u8>,
    /// Whether unused page and form resources are pruned (defaults to `true`).
    pub remove_unused: Option<bool>,
    /// Whether content and object streams are recompressed aggressively (defaults to `true`).
    pub recompress_streams: Option<bool>,
}

/// Report describing what compression changed and how many bytes were saved.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct WebCompressionReport {
    /// Original document size in bytes.
    pub original_bytes: usize,
    /// Compressed document size in bytes.
    pub compressed_bytes: usize,
    /// Bytes saved (`0` when the rewritten output is not smaller).
    pub saved_bytes: usize,
    /// Percentage saved relative to `original_bytes`.
    pub savings_percent: f64,
    /// Number of images downsampled or compacted.
    pub images_downsampled: usize,
    /// Number of images re-encoded into smaller streams.
    pub images_reencoded: usize,
    /// Number of unused resources removed from pages and forms.
    pub unused_removed: usize,
}

/// A compressed PDF file held in memory along with its optimization report.
#[wasm_bindgen]
pub struct WebCompressedDocument {
    file: Vec<u8>,
    report: WebCompressionReport,
}

impl WebCompressedDocument {
    /// Wraps compressed bytes and their report for export to JavaScript.
    pub(crate) fn new(file: Vec<u8>, report: WebCompressionReport) -> Self {
        Self { file, report }
    }

    /// Returns the report struct for Rust callers and tests.
    pub fn report(&self) -> &WebCompressionReport {
        &self.report
    }
}

#[wasm_bindgen]
impl WebCompressedDocument {
    /// Takes ownership of the compressed PDF bytes.
    pub fn take_file(&mut self) -> Vec<u8> {
        std::mem::take(&mut self.file)
    }

    /// Returns the compression statistics as JSON.
    pub fn report_json(&self) -> Result<String, JsError> {
        serde_json::to_string(&self.report).map_err(|err| JsError::new(&err.to_string()))
    }
}

impl WebCompressOptions {
    /// Decodes compression options from JSON (empty input uses defaults).
    ///
    /// # Errors
    /// Fails when the JSON is malformed or contains out-of-range values.
    pub fn from_json(json: &str) -> WebResult<Self> {
        let options: Self = if json.trim().is_empty() {
            Self::default()
        } else {
            serde_json::from_str(json)?
        };
        if let Some(dpi) = options.max_dpi
            && (!dpi.is_finite() || dpi <= 0.0)
        {
            return Err(WebError::InvalidInput("max_dpi must be positive"));
        }
        if let Some(quality) = options.jpeg_quality
            && !(1..=100).contains(&quality)
        {
            return Err(WebError::InvalidInput("jpeg_quality must be 1..=100"));
        }
        Ok(options)
    }

    /// Resolves `SizeReduction` and `SaveOptions` from these options.
    pub(crate) fn resolve(&self) -> (bool, SizeReduction, SaveOptions) {
        let preset = self.preset.unwrap_or_default();
        let (default_dpi, default_quality, allows_loss, default_level) = match preset {
            WebCompressionPreset::High => (300.0, 90, false, CompressionLevel::Balanced),
            WebCompressionPreset::Balanced => (150.0, 80, false, CompressionLevel::Smallest),
            WebCompressionPreset::Smallest => (96.0, 60, true, CompressionLevel::Smallest),
        };
        let remove_unused = self.remove_unused.unwrap_or(true);
        let recompress_streams = self.recompress_streams.unwrap_or(true);
        let compression = if recompress_streams {
            default_level
        } else {
            CompressionLevel::Fast
        };
        let reduction = SizeReduction {
            changes_images: true,
            resolution: self.max_dpi.unwrap_or(default_dpi),
            quality: self.jpeg_quality.unwrap_or(default_quality),
            allows_loss,
        };
        let save_options = SaveOptions {
            compression,
            ..SaveOptions::default()
        };
        (remove_unused, reduction, save_options)
    }
}

/// Compresses `editor` using `options` and writes the resulting PDF bytes.
pub(crate) fn compress_document(
    mut editor: DocumentEditor,
    original_bytes: usize,
    options: &WebCompressOptions,
    entropy: &mut dyn EntropySource,
) -> WebResult<WebCompressedDocument> {
    let (remove_unused, reduction, save_options) = options.resolve();
    let size_report = if remove_unused || reduction.changes_images {
        editor.reduce_size(&reduction)?
    } else {
        SizeReport::default()
    };
    let mut file = Vec::new();
    editor.save_rewritten(&save_options, entropy, &mut file)?;
    let compressed_bytes = file.len();
    let saved_bytes = original_bytes.saturating_sub(compressed_bytes);
    let savings_percent = if original_bytes == 0 {
        0.0
    } else {
        let saved = saved_bytes.to_f64().unwrap_or(0.0);
        let orig = original_bytes.to_f64().unwrap_or(1.0);
        ((saved / orig) * 1000.0).round() / 10.0
    };
    let report = WebCompressionReport {
        original_bytes,
        compressed_bytes,
        saved_bytes,
        savings_percent,
        images_downsampled: size_report.images,
        images_reencoded: size_report.images,
        unused_removed: size_report.resources,
    };
    Ok(WebCompressedDocument::new(file, report))
}

#[cfg(test)]
mod tests {
    use super::*;
    use pdf_graphics::Size;
    use pdf_object_reader::BoxedError;
    use pdf_writer::{DocumentBuilder, DocumentMetadata, PageSetup};

    struct FixedEntropy;
    impl EntropySource for FixedEntropy {
        fn fill(&mut self, buffer: &mut [u8]) -> Result<(), BoxedError> {
            for (i, byte) in buffer.iter_mut().enumerate() {
                *byte = u8::try_from(i % 251).unwrap_or(0);
            }
            Ok(())
        }
    }

    #[test]
    fn options_parse_presets_and_validate() {
        let opts = WebCompressOptions::from_json(r#"{"preset":"smallest","max_dpi":120}"#).unwrap();
        let (_, reduction, save) = opts.resolve();
        assert!((reduction.resolution - 120.0).abs() < f32::EPSILON);
        assert_eq!(reduction.quality, 60);
        assert!(reduction.allows_loss);
        assert_eq!(save.compression, CompressionLevel::Smallest);

        assert!(WebCompressOptions::from_json(r#"{"max_dpi":0}"#).is_err());
        assert!(WebCompressOptions::from_json(r#"{"jpeg_quality":0}"#).is_err());
        assert!(WebCompressOptions::from_json(r#"{"jpeg_quality":101}"#).is_err());
    }

    #[test]
    fn compress_round_trips_valid_pdf() {
        let mut builder = DocumentBuilder::new(DocumentMetadata::default());
        builder
            .draw_page(PageSetup::new(Size::LETTER), |_| Ok(()))
            .unwrap();
        let mut raw = Vec::new();
        builder
            .save(&SaveOptions::default(), &mut FixedEntropy, &mut raw)
            .unwrap();

        let doc = pdf_document::reader::PdfReader
            .read_from_bytes(raw.clone(), None)
            .unwrap();
        let editor = DocumentEditor::new(doc);
        let opts = WebCompressOptions::from_json(r#"{"preset":"balanced"}"#).unwrap();
        let mut compressed =
            compress_document(editor, raw.len(), &opts, &mut FixedEntropy).unwrap();
        assert_eq!(compressed.report().original_bytes, raw.len());
        let bytes = compressed.take_file();
        assert!(bytes.starts_with(b"%PDF-"));
    }
}
