//! Watermarks, page headers and footers, and stamp inspection/removal for browser documents.

use std::{collections::BTreeSet, sync::Arc};

use pdf_font::{PdfFontSpec, Standard14Font};
use pdf_graphics::{AlphaConstant, TextAlignment, rect::Rect};
use pdf_text_engine::WantedFont;
use pdf_writer::{
    Block, ColorSpec, ColumnWidth, DocumentEditor, EmbeddedFont, NewText, ObjectRef, PageBands,
    ParagraphStyle, Stamp, StampKind, Table, TableCell, TableRow, Watermark, WatermarkContent,
    WriteResult,
};
use serde::{Deserialize, Serialize};

use crate::error::{WebError, WebResult};

/// Default name assigned to watermarks added without an explicit name.
const DEFAULT_WATERMARK_NAME: &str = "safe-pdf-watermark";
/// Default name assigned to headers/footers added without an explicit name.
const DEFAULT_HEADER_FOOTER_NAME: &str = "safe-pdf-header-footer";

/// Layer placement for a watermark.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WebWatermarkLayer {
    /// Drawn above existing page content.
    #[default]
    Over,
    /// Drawn behind existing page content.
    Under,
}

/// JSON options accepted by `WebDocument::add_watermark`.
#[derive(Debug, Clone, Deserialize)]
pub struct WebWatermarkOptions {
    /// Watermark text to draw.
    pub text: String,
    /// Zero-based indices of pages in current document order; all pages when omitted or empty.
    pub pages: Option<Vec<usize>>,
    /// Approximate font size in points (mapped to page-relative scale when `scale` is omitted).
    pub font_size: Option<f32>,
    /// Optional explicit page-coverage scale in `(0.0, 1.0]`.
    pub scale: Option<f32>,
    /// Opacity from `0.0` to `1.0` (default `0.25`).
    pub opacity: Option<f32>,
    /// Clockwise rotation angle in degrees (default `-45.0`).
    pub rotation: Option<f32>,
    /// RGB fill color with components in `0.0..=1.0` (default `[0.5, 0.5, 0.5]`).
    pub color: Option<[f32; 3]>,
    /// Drawing layer: `"over"` (default) or `"under"`.
    pub layer: Option<WebWatermarkLayer>,
    /// Stamp name used to identify or remove this watermark later.
    pub name: Option<String>,
}

/// JSON options accepted by `WebDocument::add_header_footer`.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct WebHeaderFooterOptions {
    /// Zero-based indices of pages in current document order; all pages when omitted or empty.
    pub pages: Option<Vec<usize>>,
    /// Left-aligned header text (supports `{page}` and `{pages}`).
    pub header_left: Option<String>,
    /// Centered header text (supports `{page}` and `{pages}`).
    pub header_center: Option<String>,
    /// Right-aligned header text (supports `{page}` and `{pages}`).
    pub header_right: Option<String>,
    /// Left-aligned footer text (supports `{page}` and `{pages}`).
    pub footer_left: Option<String>,
    /// Centered footer text (supports `{page}` and `{pages}`).
    pub footer_center: Option<String>,
    /// Right-aligned footer text (supports `{page}` and `{pages}`).
    pub footer_right: Option<String>,
    /// Font size in points (default `10.0`).
    pub font_size: Option<f32>,
    /// Page margin in points (default `54.0`).
    pub margin: Option<f32>,
    /// RGB text color with components in `0.0..=1.0` (default `[0.25, 0.25, 0.25]`).
    pub color: Option<[f32; 3]>,
    /// Stamp name used to identify or remove these bands later.
    pub name: Option<String>,
}

/// JSON options accepted by `WebDocument::remove_stamps`.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct WebRemoveStampsOptions {
    /// Zero-based indices of pages in current document order; all pages when omitted or empty.
    pub pages: Option<Vec<usize>>,
    /// Optional stamp name filter; when omitted, removes all stamps on the selected pages.
    pub name: Option<String>,
}

/// One stamp entry serialized by `WebDocument::stamps`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct WebStampInfo {
    /// Zero-based index of the stamp on the page.
    pub id: usize,
    /// Name the stamp was created with, or `null` for unnamed stamps.
    pub name: Option<String>,
    /// Kind of stamp: `"header"`, `"footer"`, or `"watermark"`.
    pub kind: &'static str,
    /// Zero-based page index in current document order.
    pub page: usize,
}

/// Validated watermark request ready to apply to a [`DocumentEditor`].
#[derive(Debug, Clone)]
pub(crate) struct PreparedWatermark {
    /// Zero-based target page indices.
    pub pages: BTreeSet<usize>,
    /// Text to draw.
    pub text: String,
    /// Stamp name.
    pub name: String,
    /// Opacity.
    pub opacity: AlphaConstant,
    /// Clockwise angle in degrees.
    pub angle: f32,
    /// Coverage scale.
    pub scale: f32,
    /// Fill color.
    pub color: ColorSpec,
    /// Whether drawn behind existing content.
    pub is_behind: bool,
}

/// Validated header/footer request ready to apply to a [`DocumentEditor`].
#[derive(Debug, Clone)]
pub(crate) struct PreparedHeaderFooter {
    /// Zero-based target page indices.
    pub pages: BTreeSet<usize>,
    /// Header left, center, right templates.
    pub header: [Option<String>; 3],
    /// Footer left, center, right templates.
    pub footer: [Option<String>; 3],
    /// Stamp name.
    pub name: String,
    /// Font size in points.
    pub font_size: f32,
    /// Margin in points.
    pub margin: f32,
    /// Distance from page edge in points.
    pub distance: f32,
    /// Text color.
    pub color: ColorSpec,
}

/// Validated stamp removal request ready to apply to a [`DocumentEditor`].
#[derive(Debug, Clone)]
pub(crate) struct PreparedRemoveStamps {
    /// Zero-based target page indices.
    pub pages: BTreeSet<usize>,
    /// Optional stamp name filter.
    pub name: Option<String>,
}

impl WebWatermarkOptions {
    /// Decodes and validates watermark options against `page_count`.
    ///
    /// # Errors
    /// Fails on invalid JSON, empty text, or out-of-range page indices / numeric options.
    pub(crate) fn prepare(json: &str, page_count: usize) -> WebResult<PreparedWatermark> {
        let opts: Self = serde_json::from_str(json)?;
        if opts.text.trim().is_empty() {
            return Err(WebError::InvalidInput("watermark text must not be empty"));
        }
        let opacity = opts.opacity.unwrap_or(0.25);
        if !opacity.is_finite() || !(0.0..=1.0).contains(&opacity) {
            return Err(WebError::InvalidInput("opacity must be between 0 and 1"));
        }
        let angle = opts.rotation.unwrap_or(-45.0);
        if !angle.is_finite() {
            return Err(WebError::InvalidInput("rotation must be finite"));
        }
        let scale = match (opts.scale, opts.font_size) {
            (Some(scale), _) => scale,
            (None, Some(size)) => {
                if !size.is_finite() || size <= 0.0 {
                    return Err(WebError::InvalidInput("font_size must be positive"));
                }
                (size / 80.0).clamp(0.15, 0.95)
            }
            (None, None) => 0.7,
        };
        if !scale.is_finite() || !(0.01..=1.0).contains(&scale) {
            return Err(WebError::InvalidInput("scale must be in (0, 1]"));
        }
        let color = opts
            .color
            .map(validate_rgb)
            .transpose()?
            .unwrap_or(ColorSpec::Gray(0.5));
        let pages = resolve_pages(opts.pages.as_deref(), page_count)?;
        let name = opts
            .name
            .filter(|n| !n.trim().is_empty())
            .unwrap_or_else(|| DEFAULT_WATERMARK_NAME.to_owned());
        Ok(PreparedWatermark {
            pages,
            text: opts.text,
            name,
            opacity: AlphaConstant::new(opacity),
            angle,
            scale,
            color,
            is_behind: opts.layer.unwrap_or_default() == WebWatermarkLayer::Under,
        })
    }
}

impl PreparedWatermark {
    /// Applies this watermark to `editor`.
    pub(crate) fn apply(&self, editor: &mut DocumentEditor) -> WriteResult<()> {
        let fonts = embed_fonts_for_text(editor, &self.text)?;
        let watermark = Watermark {
            name: self.name.clone(),
            content: WatermarkContent::Text {
                text: self.text.clone(),
                fonts,
                color: self.color.clone(),
            },
            opacity: self.opacity,
            angle: self.angle,
            scale: self.scale,
            is_behind: self.is_behind,
        };
        editor.add_watermark(&self.pages, &watermark)
    }
}

impl WebHeaderFooterOptions {
    /// Decodes and validates header/footer options against `page_count`.
    ///
    /// # Errors
    /// Fails when JSON is invalid, all slots are empty, or parameters are out of range.
    pub(crate) fn prepare(json: &str, page_count: usize) -> WebResult<PreparedHeaderFooter> {
        let opts: Self = serde_json::from_str(json)?;
        let clean = |slot: Option<String>| slot.filter(|text| !text.trim().is_empty());
        let header = [
            clean(opts.header_left),
            clean(opts.header_center),
            clean(opts.header_right),
        ];
        let footer = [
            clean(opts.footer_left),
            clean(opts.footer_center),
            clean(opts.footer_right),
        ];
        if header.iter().all(Option::is_none) && footer.iter().all(Option::is_none) {
            return Err(WebError::InvalidInput(
                "at least one header or footer slot must be non-empty",
            ));
        }
        let font_size = opts.font_size.unwrap_or(10.0);
        if !font_size.is_finite() || font_size <= 0.0 {
            return Err(WebError::InvalidInput("font_size must be positive"));
        }
        let margin = opts.margin.unwrap_or(54.0);
        if !margin.is_finite() || margin <= font_size {
            return Err(WebError::InvalidInput(
                "margin must be larger than font_size",
            ));
        }
        let distance = ((margin - font_size * 1.4) * 0.5).clamp(8.0, margin * 0.5);
        let color = opts
            .color
            .map(validate_rgb)
            .transpose()?
            .unwrap_or(ColorSpec::Rgb([0.25, 0.25, 0.25]));
        let pages = resolve_pages(opts.pages.as_deref(), page_count)?;
        let name = opts
            .name
            .filter(|n| !n.trim().is_empty())
            .unwrap_or_else(|| DEFAULT_HEADER_FOOTER_NAME.to_owned());
        Ok(PreparedHeaderFooter {
            pages,
            header,
            footer,
            name,
            font_size,
            margin,
            distance,
            color,
        })
    }
}

impl PreparedHeaderFooter {
    /// Applies these headers and footers to `editor`.
    pub(crate) fn apply(&self, editor: &mut DocumentEditor) -> WriteResult<()> {
        let mut chars = String::from("0123456789 ");
        for slot in self.header.iter().chain(&self.footer).flatten() {
            chars.push_str(slot);
        }
        let fonts = embed_fonts_for_text(editor, &chars)?;
        let embedded = editor.assets().fonts.clone();
        let margins = Rect::from([self.margin; 4]);
        editor.add_page_bands(&self.pages, &self.name, &margins, |page| {
            let header = build_band_blocks(
                &self.header,
                page.number,
                page.count,
                &fonts,
                &embedded,
                self.font_size,
                &self.color,
            )?;
            let footer = build_band_blocks(
                &self.footer,
                page.number,
                page.count,
                &fonts,
                &embedded,
                self.font_size,
                &self.color,
            )?;
            Ok(PageBands {
                header,
                footer,
                distance: self.distance,
            })
        })
    }
}

impl WebRemoveStampsOptions {
    /// Decodes and validates stamp removal options against `page_count`.
    ///
    /// # Errors
    /// Fails on invalid JSON or out-of-range page indices.
    pub(crate) fn prepare(json: &str, page_count: usize) -> WebResult<PreparedRemoveStamps> {
        let opts: Self = if json.trim().is_empty() {
            Self::default()
        } else {
            serde_json::from_str(json)?
        };
        let pages = resolve_pages(opts.pages.as_deref(), page_count)?;
        let name = opts.name.filter(|n| !n.trim().is_empty());
        Ok(PreparedRemoveStamps { pages, name })
    }
}

impl PreparedRemoveStamps {
    /// Removes matching stamps from `editor` and returns how many were removed.
    pub(crate) fn apply(&self, editor: &mut DocumentEditor) -> WriteResult<usize> {
        let mut removed = 0_usize;
        for &page in &self.pages {
            let count = editor.remove_stamps(page, |stamp| match &self.name {
                Some(name) => stamp.name.as_deref() == Some(name.as_str()),
                None => true,
            })?;
            removed = removed.saturating_add(count);
        }
        Ok(removed)
    }
}

/// Converts a list of [`Stamp`]s on `page` into JSON-serializable [`WebStampInfo`] items.
pub(crate) fn format_stamps(page: usize, stamps: Vec<Stamp>) -> Vec<WebStampInfo> {
    stamps
        .into_iter()
        .enumerate()
        .map(|(id, stamp)| WebStampInfo {
            id,
            name: stamp.name,
            kind: match stamp.kind {
                StampKind::Header => "header",
                StampKind::Footer => "footer",
                StampKind::Watermark => "watermark",
            },
            page,
        })
        .collect()
}

/// Builds either a single aligned paragraph (when one slot is set) or a 3-column borderless
/// table (when multiple slots are set) for one header or footer band.
fn build_band_blocks(
    slots: &[Option<String>; 3],
    page_number: usize,
    page_count: usize,
    fonts: &[ObjectRef<EmbeddedFont>],
    embedded: &pdf_writer::FontSet,
    font_size: f32,
    color: &ColorSpec,
) -> WriteResult<Vec<Block>> {
    let alignments = [
        TextAlignment::Start,
        TextAlignment::Center,
        TextAlignment::End,
    ];
    let populated: Vec<(usize, String)> = slots
        .iter()
        .enumerate()
        .filter_map(|(idx, slot)| {
            let template = slot.as_ref()?;
            let expanded = template
                .replace("{page}", &page_number.to_string())
                .replace("{pages}", &page_count.to_string());
            Some((idx, expanded))
        })
        .collect();
    if populated.is_empty() {
        return Ok(Vec::new());
    }
    let make_paragraph = |text: String, alignment: TextAlignment| {
        NewText {
            text,
            fonts: fonts.to_vec(),
            size: font_size,
            color: color.clone(),
            style: ParagraphStyle {
                alignment,
                ..ParagraphStyle::default()
            },
        }
        .to_paragraph(embedded)
    };
    if populated.len() == 1
        && let Some((idx, text)) = populated.into_iter().next()
    {
        let alignment = alignments
            .get(idx)
            .copied()
            .unwrap_or(TextAlignment::Center);
        return Ok(vec![Block::Paragraph(make_paragraph(text, alignment)?)]);
    }
    let mut cells = Vec::with_capacity(3);
    for (idx, alignment) in alignments.into_iter().enumerate() {
        let content = match slots.get(idx).and_then(|s| s.as_ref()) {
            Some(template) => {
                let expanded = template
                    .replace("{page}", &page_number.to_string())
                    .replace("{pages}", &page_count.to_string());
                vec![Block::Paragraph(make_paragraph(expanded, alignment)?)]
            }
            None => Vec::new(),
        };
        cells.push(TableCell::new(content));
    }
    Ok(vec![Block::Table(Table {
        columns: vec![
            ColumnWidth::Share(1.0),
            ColumnWidth::Share(1.0),
            ColumnWidth::Share(1.0),
        ],
        header: Vec::new(),
        body: vec![TableRow { cells }],
        cell_padding: 0.0,
        border: None,
    })])
}

/// Embeds bundled Helvetica plus any fallback fonts needed to draw `text`.
fn embed_fonts_for_text(
    editor: &mut DocumentEditor,
    text: &str,
) -> WriteResult<Vec<ObjectRef<EmbeddedFont>>> {
    let font_system = Arc::clone(editor.font_system());
    let mut embedded = Vec::new();
    if let Ok(Some(source)) = font_system.standard_font_program(Standard14Font::Helvetica) {
        embedded.push(editor.assets().embed_font(source)?);
    }
    let probe = NewText {
        text: text.to_owned(),
        fonts: embedded.clone(),
        size: 1.0,
        color: ColorSpec::Gray(0.0),
        style: ParagraphStyle::default(),
    };
    let lacking = probe.undrawable_characters(&editor.assets().fonts)?;
    if !lacking.is_empty() {
        let like = PdfFontSpec::from(Standard14Font::Helvetica);
        let fallback = font_system.fallback_fonts_for(&WantedFont::like(&like), &lacking);
        for font in fallback {
            if let Ok(font_ref) = editor.assets().embed_font(font.source) {
                embedded.push(font_ref);
            }
        }
    }
    if embedded.is_empty() {
        // Fallback when bundled font list has no Helvetica; embed any available fallback.
        let like = PdfFontSpec::from(Standard14Font::Helvetica);
        for font in font_system.fallback_fonts_for(&WantedFont::like(&like), text) {
            if let Ok(font_ref) = editor.assets().embed_font(font.source) {
                embedded.push(font_ref);
            }
        }
    }
    Ok(embedded)
}

/// Resolves an optional list of 0-based page indices into a non-empty sorted set.
fn resolve_pages(pages: Option<&[usize]>, page_count: usize) -> WebResult<BTreeSet<usize>> {
    if page_count == 0 {
        return Err(WebError::InvalidInput("document has no pages"));
    }
    match pages {
        Some(list) if !list.is_empty() => {
            let mut set = BTreeSet::new();
            for &idx in list {
                if idx >= page_count {
                    return Err(WebError::InvalidInput("page index out of range"));
                }
                set.insert(idx);
            }
            Ok(set)
        }
        _ => Ok((0..page_count).collect()),
    }
}

/// Validates RGB color components in `0.0..=1.0`.
fn validate_rgb(rgb: [f32; 3]) -> WebResult<ColorSpec> {
    if rgb
        .iter()
        .all(|component| component.is_finite() && (0.0..=1.0).contains(component))
    {
        Ok(ColorSpec::Rgb(rgb))
    } else {
        Err(WebError::InvalidInput(
            "color RGB components must be in 0..=1",
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pdf_graphics::Size;
    use pdf_object_reader::BoxedError;
    use pdf_writer::{DocumentBuilder, DocumentMetadata, EntropySource, PageSetup, SaveOptions};

    struct FixedEntropy;
    impl EntropySource for FixedEntropy {
        fn fill(&mut self, buffer: &mut [u8]) -> Result<(), BoxedError> {
            for (i, byte) in buffer.iter_mut().enumerate() {
                *byte = u8::try_from(i % 251).unwrap_or(0);
            }
            Ok(())
        }
    }

    fn blank_editor() -> DocumentEditor {
        let mut builder = DocumentBuilder::new(DocumentMetadata::default());
        builder
            .draw_page(PageSetup::new(Size::LETTER), |_| Ok(()))
            .unwrap();
        let mut bytes = Vec::new();
        builder
            .save(&SaveOptions::default(), &mut FixedEntropy, &mut bytes)
            .unwrap();
        let doc = pdf_document::reader::PdfReader
            .read_from_bytes(bytes, None)
            .unwrap();
        DocumentEditor::new(doc)
    }

    #[test]
    fn watermark_header_footer_and_remove_round_trip() {
        let mut editor = blank_editor();
        let wm = WebWatermarkOptions::prepare(
            r#"{"text":"DRAFT","opacity":0.3,"rotation":-45,"name":"draft-wm"}"#,
            1,
        )
        .unwrap();
        wm.apply(&mut editor).unwrap();

        let hf = WebHeaderFooterOptions::prepare(
            r#"{"header_left":"Acme","header_right":"Page {page} of {pages}","footer_center":"Confidential","name":"hf-1"}"#,
            1,
        )
        .unwrap();
        hf.apply(&mut editor).unwrap();

        let listed = format_stamps(0, editor.stamps(0).unwrap());
        assert_eq!(listed.len(), 3);
        let first = listed.first().unwrap();
        assert_eq!(first.kind, "watermark");
        assert_eq!(first.name.as_deref(), Some("draft-wm"));

        let rem = WebRemoveStampsOptions::prepare(r#"{"name":"draft-wm"}"#, 1).unwrap();
        assert_eq!(rem.apply(&mut editor).unwrap(), 1);
        assert_eq!(editor.stamps(0).unwrap().len(), 2);

        let rem_all = WebRemoveStampsOptions::prepare(r#"{}"#, 1).unwrap();
        assert_eq!(rem_all.apply(&mut editor).unwrap(), 2);
        assert!(editor.stamps(0).unwrap().is_empty());
    }
}
