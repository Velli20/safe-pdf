//! Creating new PDF documents from images or Markdown directly in WebAssembly.

use pdf_font::Standard14Font;
use pdf_graphics::{LineStyle, Size, TextAlignment, rect::Rect};
use pdf_structure::{ListNumbering, StructureRole};
use pdf_text_engine::FontSystem;
use pdf_writer::{
    Block, ColorSpec, ColumnWidth, DocumentBuilder, DocumentMetadata, EmbeddedFont, EntropySource,
    Flow, ImagePage, ImageXObject, List, ListItem, ObjectRef, PageBands, PageSetup, Paragraph,
    ParagraphStyle, PathStroke, SaveOptions, Table, TableCell, TableRow, TextRun, TextStyle,
    WriteError,
};
use serde::Deserialize;
use wasm_bindgen::JsCast;
use wasm_bindgen::prelude::*;

use crate::{
    browser_entropy::BrowserEntropy,
    error::{WebError, WebResult},
};

/// Default DPI when fitting page dimensions to image pixels.
const DEFAULT_IMAGE_DPI: f32 = 150.0;

/// Page size choice for image-to-PDF conversion.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WebImagePageSize {
    /// Size each page to match the image dimensions at 150 DPI.
    #[default]
    Fit,
    /// ISO A4 (595 x 842 pt).
    A4,
    /// US Letter (612 x 792 pt).
    Letter,
}

/// JSON options accepted by `create_pdf_from_images`.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct WebCreateFromImagesOptions {
    /// Page sizing strategy: `"fit"` (default), `"a4"`, or `"letter"`.
    pub page_size: Option<WebImagePageSize>,
    /// Margin in points when using `"a4"` or `"letter"` (default `36.0`).
    pub margin: Option<f32>,
    /// Optional document title metadata.
    pub title: Option<String>,
}

/// Page size choice for Markdown-to-PDF creation.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WebDocumentPageSize {
    /// ISO A4 (595 x 842 pt).
    A4,
    /// US Letter (612 x 792 pt).
    #[default]
    Letter,
}

/// JSON options accepted by `create_pdf_from_markdown`.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct WebCreateFromMarkdownOptions {
    /// Optional document title metadata.
    pub title: Option<String>,
    /// Page size: `"a4"` or `"letter"` (default `"letter"`).
    pub page_size: Option<WebDocumentPageSize>,
    /// Page margin on all sides in points (default `54.0`).
    pub margin: Option<f32>,
    /// Optional running page header text (supports `{page}` and `{pages}`).
    pub header: Option<String>,
    /// Optional running page footer text (supports `{page}` and `{pages}`).
    pub footer: Option<String>,
}

/// Creates a PDF containing one page per PNG/JPEG image in `images` (a JS `Array` of `Uint8Array`).
///
/// `options_json` accepts `{ "page_size"?: "fit"|"a4"|"letter", "margin"?: number, "title"?: string }`.
#[wasm_bindgen]
pub fn create_pdf_from_images(
    images: js_sys::Array,
    options_json: Option<String>,
) -> Result<Vec<u8>, JsError> {
    let mut files = Vec::with_capacity(usize::try_from(images.length()).unwrap_or(0));
    for value in images.iter() {
        let array = value
            .dyn_into::<js_sys::Uint8Array>()
            .map_err(|_| JsError::new("each image entry must be a Uint8Array"))?;
        files.push(array.to_vec());
    }
    create_pdf_from_image_bytes(&files, options_json.as_deref(), &mut BrowserEntropy)
        .map_err(|err| JsError::new(&err.to_string()))
}

/// Creates a PDF laid out from Markdown (`#`/`##`/`###` headings, paragraphs, bold/italic/code,
/// bullet and numbered lists, and GFM tables).
///
/// `options_json` accepts `{ "title"?: string, "page_size"?: "a4"|"letter", "margin"?: number, "header"?: string, "footer"?: string }`.
#[wasm_bindgen]
pub fn create_pdf_from_markdown(
    markdown: &str,
    options_json: Option<String>,
) -> Result<Vec<u8>, JsError> {
    create_pdf_from_markdown_inner(markdown, options_json.as_deref(), &mut BrowserEntropy)
        .map_err(|err| JsError::new(&err.to_string()))
}

/// Rust-callable implementation of [`create_pdf_from_images`].
pub(crate) fn create_pdf_from_image_bytes(
    files: &[Vec<u8>],
    options_json: Option<&str>,
    entropy: &mut dyn EntropySource,
) -> WebResult<Vec<u8>> {
    if files.is_empty() {
        return Err(WebError::InvalidInput("at least one image is required"));
    }
    let options: WebCreateFromImagesOptions = match options_json {
        None => WebCreateFromImagesOptions::default(),
        Some(text) if text.trim().is_empty() => WebCreateFromImagesOptions::default(),
        Some(text) => serde_json::from_str(text)?,
    };
    let margin = options.margin.unwrap_or(36.0);
    if !margin.is_finite() || margin < 0.0 {
        return Err(WebError::InvalidInput("margin must be non-negative"));
    }
    let page = match options.page_size.unwrap_or_default() {
        WebImagePageSize::Fit => ImagePage::Resolution(DEFAULT_IMAGE_DPI),
        WebImagePageSize::A4 => ImagePage::Fixed {
            size: Size::A4,
            margin,
        },
        WebImagePageSize::Letter => ImagePage::Fixed {
            size: Size::LETTER,
            margin,
        },
    };
    let mut builder = DocumentBuilder::new(DocumentMetadata {
        title: options.title,
        creator: Some("Safe-PDF Web Studio".to_owned()),
        ..DocumentMetadata::default()
    });
    for bytes in files {
        let image = ImageXObject::from_file(bytes.clone().into()).map_err(WriteError::from)?;
        let image_ref = builder
            .assets()
            .objects
            .add(&image)
            .map_err(WriteError::from)?;
        builder.draw_image_page(image_ref, &page)?;
    }
    let mut out = Vec::new();
    builder.save(&SaveOptions::default(), entropy, &mut out)?;
    Ok(out)
}

/// Font handles embedded for Markdown rendering.
struct MarkdownFonts {
    regular: ObjectRef<EmbeddedFont>,
    bold: ObjectRef<EmbeddedFont>,
    italic: ObjectRef<EmbeddedFont>,
    mono: ObjectRef<EmbeddedFont>,
}

impl MarkdownFonts {
    /// Embeds bundled Helvetica (regular, bold, oblique) and Courier fonts into `builder`.
    fn embed(builder: &mut DocumentBuilder) -> WebResult<Self> {
        let system = FontSystem::bundled();
        let embed_one = |builder: &mut DocumentBuilder,
                         std_font: Standard14Font|
         -> WebResult<ObjectRef<EmbeddedFont>> {
            let source = system
                .standard_font_program(std_font)?
                .ok_or(WebError::InvalidInput("missing bundled standard font"))?;
            Ok(builder.assets().embed_font(source)?)
        };
        let regular = embed_one(builder, Standard14Font::Helvetica)?;
        let bold = embed_one(builder, Standard14Font::HelveticaBold).unwrap_or(regular);
        let italic = embed_one(builder, Standard14Font::HelveticaOblique).unwrap_or(regular);
        let mono = embed_one(builder, Standard14Font::Courier).unwrap_or(regular);
        Ok(Self {
            regular,
            bold,
            italic,
            mono,
        })
    }

    fn body_style(&self) -> TextStyle {
        TextStyle {
            font: self.regular,
            size: 11.0,
            color: ColorSpec::Rgb([0.12, 0.14, 0.18]),
        }
    }

    fn bold_style(&self, size: f32, color: ColorSpec) -> TextStyle {
        TextStyle {
            font: self.bold,
            size,
            color,
        }
    }

    fn italic_style(&self, size: f32) -> TextStyle {
        TextStyle {
            font: self.italic,
            size,
            color: ColorSpec::Rgb([0.12, 0.14, 0.18]),
        }
    }

    fn mono_style(&self, size: f32) -> TextStyle {
        TextStyle {
            font: self.mono,
            size,
            color: ColorSpec::Rgb([0.18, 0.22, 0.30]),
        }
    }
}

/// Rust-callable implementation of [`create_pdf_from_markdown`].
pub(crate) fn create_pdf_from_markdown_inner(
    markdown: &str,
    options_json: Option<&str>,
    entropy: &mut dyn EntropySource,
) -> WebResult<Vec<u8>> {
    let options: WebCreateFromMarkdownOptions = match options_json {
        None => WebCreateFromMarkdownOptions::default(),
        Some(text) if text.trim().is_empty() => WebCreateFromMarkdownOptions::default(),
        Some(text) => serde_json::from_str(text)?,
    };
    let margin = options.margin.unwrap_or(54.0);
    if !margin.is_finite() || !(18.0..=180.0).contains(&margin) {
        return Err(WebError::InvalidInput("margin must be between 18 and 180"));
    }
    let size = match options.page_size.unwrap_or_default() {
        WebDocumentPageSize::A4 => Size::A4,
        WebDocumentPageSize::Letter => Size::LETTER,
    };
    let mut builder = DocumentBuilder::new(DocumentMetadata {
        title: options.title.clone(),
        creator: Some("Safe-PDF Web Studio".to_owned()),
        language: Some("en-US".to_owned()),
        ..DocumentMetadata::default()
    });
    let fonts = MarkdownFonts::embed(&mut builder)?;
    let mut flow = parse_markdown_to_flow(markdown, &fonts);
    if flow.blocks.is_empty() {
        flow.push(Block::Paragraph(Paragraph::new(" ", fonts.body_style())));
    }
    let setup = PageSetup::new(size);
    let margins = Rect::from([margin; 4]);
    let header_tpl = options.header.filter(|text| !text.trim().is_empty());
    let footer_tpl = options.footer.filter(|text| !text.trim().is_empty());
    if header_tpl.is_some() || footer_tpl.is_some() {
        let band_style = TextStyle {
            font: fonts.regular,
            size: 9.0,
            color: ColorSpec::Rgb([0.42, 0.45, 0.50]),
        };
        let distance = (margin * 0.42).clamp(12.0, margin - 14.0);
        flow.draw_with_bands(&mut builder, &setup, &margins, |page| {
            let expand = |tpl: &str| {
                tpl.replace("{page}", &page.number.to_string())
                    .replace("{pages}", &page.count.to_string())
            };
            let make_band = |tpl: &Option<String>, align: TextAlignment| {
                tpl.as_ref().map_or_else(Vec::new, |text| {
                    let mut para = Paragraph::new(expand(text), band_style.clone());
                    para.style.alignment = align;
                    vec![Block::Paragraph(para)]
                })
            };
            PageBands {
                header: make_band(&header_tpl, TextAlignment::Start),
                footer: make_band(&footer_tpl, TextAlignment::Center),
                distance,
            }
        })?;
    } else {
        flow.draw(&mut builder, &setup, &margins)?;
    }
    let mut out = Vec::new();
    builder.save(&SaveOptions::default(), entropy, &mut out)?;
    Ok(out)
}

/// Parses a subset of GitHub Flavored Markdown into [`Flow`] blocks.
fn parse_markdown_to_flow(markdown: &str, fonts: &MarkdownFonts) -> Flow {
    let mut flow = Flow::default();
    let lines: Vec<&str> = markdown.lines().collect();
    let mut idx = 0_usize;

    while let Some(&raw_line) = lines.get(idx) {
        let line = raw_line.trim();
        if line.is_empty() {
            idx = idx.saturating_add(1);
            continue;
        }
        // Horizontal rule
        if is_horizontal_rule(line) {
            flow.push(Block::Spacer(12.0));
            idx = idx.saturating_add(1);
            continue;
        }
        // Headings (# .. ####)
        if let Some((level, heading_text)) = parse_heading(line) {
            flow.push(build_heading(level, heading_text, fonts));
            idx = idx.saturating_add(1);
            continue;
        }
        // Fenced code block
        if line.starts_with("```") {
            idx = idx.saturating_add(1);
            let mut code_lines = Vec::new();
            while let Some(&code_line) = lines.get(idx) {
                idx = idx.saturating_add(1);
                if code_line.trim().starts_with("```") {
                    break;
                }
                code_lines.push(code_line);
            }
            let code_text = code_lines.join("\n");
            if !code_text.is_empty() {
                let mut para = Paragraph::new(code_text, fonts.mono_style(9.5));
                para.style.space_before = 4.0;
                para.style.space_after = 8.0;
                para.style.first_line_indent = 8.0;
                flow.push(Block::Paragraph(para));
            }
            continue;
        }
        // Markdown table
        if is_table_start(&lines, idx) {
            let (table, consumed) = parse_table(&lines, idx, fonts);
            flow.push(Block::Table(table));
            flow.push(Block::Spacer(8.0));
            idx = idx.saturating_add(consumed);
            continue;
        }
        // Unordered list
        if parse_bullet_item(line).is_some() {
            let mut items = Vec::new();
            while let Some(&item_line) = lines.get(idx) {
                let Some(text) = parse_bullet_item(item_line.trim()) else {
                    break;
                };
                let mut para = build_inline_paragraph(text, fonts);
                para.style.space_after = 3.0;
                items.push(ListItem::new(vec![Block::Paragraph(para)]));
                idx = idx.saturating_add(1);
            }
            flow.push(Block::List(List {
                numbering: ListNumbering::Disc,
                start: 1,
                label_style: fonts.body_style(),
                indent: 16.0,
                items,
            }));
            flow.push(Block::Spacer(6.0));
            continue;
        }
        // Ordered list
        if parse_ordered_item(line).is_some() {
            let mut items = Vec::new();
            while let Some(&item_line) = lines.get(idx) {
                let Some(text) = parse_ordered_item(item_line.trim()) else {
                    break;
                };
                let mut para = build_inline_paragraph(text, fonts);
                para.style.space_after = 3.0;
                items.push(ListItem::new(vec![Block::Paragraph(para)]));
                idx = idx.saturating_add(1);
            }
            flow.push(Block::List(List {
                numbering: ListNumbering::Decimal,
                start: 1,
                label_style: fonts.body_style(),
                indent: 20.0,
                items,
            }));
            flow.push(Block::Spacer(6.0));
            continue;
        }
        // Paragraph (collect consecutive plain lines)
        let mut buf = Vec::new();
        while let Some(&p_line) = lines.get(idx) {
            let trimmed = p_line.trim();
            if trimmed.is_empty()
                || is_horizontal_rule(trimmed)
                || parse_heading(trimmed).is_some()
                || trimmed.starts_with("```")
                || parse_bullet_item(trimmed).is_some()
                || parse_ordered_item(trimmed).is_some()
                || is_table_start(&lines, idx)
            {
                break;
            }
            buf.push(trimmed);
            idx = idx.saturating_add(1);
        }
        if !buf.is_empty() {
            let mut para = build_inline_paragraph(&buf.join(" "), fonts);
            para.style.space_after = 8.0;
            para.style.line_height = 1.35;
            flow.push(Block::Paragraph(para));
        }
    }
    flow
}

fn is_horizontal_rule(line: &str) -> bool {
    let bytes = line.as_bytes();
    bytes.len() >= 3
        && (bytes.iter().all(|&b| b == b'-' || b == b' ')
            || bytes.iter().all(|&b| b == b'*' || b == b' '))
        && bytes.iter().filter(|&&b| b != b' ').count() >= 3
}

fn parse_heading(line: &str) -> Option<(u8, &str)> {
    let hashes = line.bytes().take_while(|&b| b == b'#').count();
    if !(1..=6).contains(&hashes) {
        return None;
    }
    let rest = line.get(hashes..)?.strip_prefix(' ')?.trim();
    if rest.is_empty() {
        return None;
    }
    Some((u8::try_from(hashes).ok()?, rest))
}

fn build_heading(level: u8, text: &str, fonts: &MarkdownFonts) -> Block {
    let (size, space_before, space_after) = match level {
        1 => (21.0, 4.0, 10.0),
        2 => (15.5, 14.0, 6.0),
        3 => (13.0, 10.0, 4.0),
        _ => (11.5, 8.0, 4.0),
    };
    let color = ColorSpec::Rgb([0.07, 0.11, 0.20]);
    let mut para = Paragraph::new(text, fonts.bold_style(size, color));
    para.role = StructureRole::Heading(level);
    para.style = ParagraphStyle {
        space_before,
        space_after,
        line_height: 1.25,
        ..ParagraphStyle::default()
    };
    Block::Paragraph(para)
}

fn parse_bullet_item(line: &str) -> Option<&str> {
    line.strip_prefix("- ")
        .or_else(|| line.strip_prefix("* "))
        .or_else(|| line.strip_prefix("+ "))
        .map(str::trim)
        .filter(|text| !text.is_empty())
}

fn parse_ordered_item(line: &str) -> Option<&str> {
    let digits = line.bytes().take_while(u8::is_ascii_digit).count();
    if digits == 0 {
        return None;
    }
    let rest = line.get(digits..)?;
    rest.strip_prefix(". ")
        .or_else(|| rest.strip_prefix(") "))
        .map(str::trim)
        .filter(|text| !text.is_empty())
}

fn is_table_start(lines: &[&str], idx: usize) -> bool {
    let Some(header) = lines.get(idx).map(|s| s.trim()) else {
        return false;
    };
    let Some(separator) = lines.get(idx.saturating_add(1)).map(|s| s.trim()) else {
        return false;
    };
    header.contains('|') && is_table_separator(separator)
}

fn is_table_separator(line: &str) -> bool {
    let trimmed = line.trim().trim_matches('|');
    if trimmed.is_empty() {
        return false;
    }
    trimmed.split('|').all(|cell| {
        let cell = cell.trim();
        !cell.is_empty() && cell.bytes().all(|b| matches!(b, b'-' | b':'))
    })
}

fn split_table_cells(line: &str) -> Vec<&str> {
    line.trim()
        .trim_matches('|')
        .split('|')
        .map(str::trim)
        .collect()
}

fn parse_table(lines: &[&str], start: usize, fonts: &MarkdownFonts) -> (Table, usize) {
    let header_cells = lines
        .get(start)
        .map(|line| split_table_cells(line))
        .unwrap_or_default();
    let col_count = header_cells.len().max(1);
    let header_style = fonts.bold_style(10.0, ColorSpec::Rgb([0.09, 0.13, 0.22]));
    let header_row = TableRow {
        cells: header_cells
            .into_iter()
            .map(|cell| {
                TableCell::new(vec![Block::Paragraph(Paragraph::new(
                    cell,
                    header_style.clone(),
                ))])
            })
            .collect(),
    };

    let mut consumed = 2_usize;
    let mut body = Vec::new();
    while let Some(&raw) = lines.get(start.saturating_add(consumed)) {
        let trimmed = raw.trim();
        if trimmed.is_empty() || !trimmed.contains('|') {
            break;
        }
        let mut cells: Vec<TableCell> = split_table_cells(trimmed)
            .into_iter()
            .take(col_count)
            .map(|cell| TableCell::new(vec![Block::Paragraph(build_inline_paragraph(cell, fonts))]))
            .collect();
        while cells.len() < col_count {
            cells.push(TableCell::new(Vec::new()));
        }
        body.push(TableRow { cells });
        consumed = consumed.saturating_add(1);
    }

    let table = Table {
        columns: vec![ColumnWidth::Share(1.0); col_count],
        header: vec![header_row],
        body,
        cell_padding: 6.0,
        border: Some(PathStroke {
            color: ColorSpec::Rgb([0.80, 0.83, 0.88]),
            line: LineStyle {
                width: 0.6,
                ..LineStyle::default()
            },
        }),
    };
    (table, consumed)
}

/// Parses inline `**bold**`, `*italic*`, and `` `code` `` spans into [`TextRun`]s.
fn build_inline_paragraph(text: &str, fonts: &MarkdownFonts) -> Paragraph {
    let body = fonts.body_style();
    let bold = fonts.bold_style(body.size, body.color.clone());
    let italic = fonts.italic_style(body.size);
    let mono = fonts.mono_style(body.size - 1.0);

    let mut runs = Vec::new();
    let mut rest = text;
    while !rest.is_empty() {
        if let Some(after_open) = rest.strip_prefix("**")
            && let Some((inner, after_close)) = after_open.split_once("**")
            && !inner.is_empty()
        {
            runs.push(TextRun::new(inner, bold.clone()));
            rest = after_close;
            continue;
        }
        if let Some(after_open) = rest.strip_prefix('`')
            && let Some((inner, after_close)) = after_open.split_once('`')
            && !inner.is_empty()
        {
            runs.push(TextRun::new(inner, mono.clone()));
            rest = after_close;
            continue;
        }
        if let Some(after_open) = rest.strip_prefix('*')
            && !after_open.starts_with('*')
            && let Some((inner, after_close)) = after_open.split_once('*')
            && !inner.is_empty()
        {
            runs.push(TextRun::new(inner, italic.clone()));
            rest = after_close;
            continue;
        }
        // Advance until next potential delimiter.
        let next_delim = rest
            .char_indices()
            .skip(1)
            .find(|&(_, ch)| ch == '*' || ch == '`')
            .map_or(rest.len(), |(pos, _)| pos);
        if let Some(plain) = rest.get(..next_delim) {
            runs.push(TextRun::new(plain, body.clone()));
        }
        rest = rest.get(next_delim..).unwrap_or_default();
    }
    if runs.is_empty() {
        runs.push(TextRun::new(text, body));
    }
    Paragraph {
        runs,
        style: ParagraphStyle::default(),
        role: StructureRole::Paragraph,
        destination: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pdf_object_reader::BoxedError;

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
    fn markdown_creates_readable_pdf() {
        let md = "# Quarterly Brief\n\nThis has **bold**, *italic*, and `inline` text.\n\n## Highlights\n\n- First item\n- Second item\n\n| Metric | Value |\n| --- | --- |\n| Users | 12,400 |\n";
        let bytes = create_pdf_from_markdown_inner(
            md,
            Some(r#"{"title":"Brief","page_size":"a4","header":"Brief","footer":"Page {page} of {pages}"}"#),
            &mut FixedEntropy,
        )
        .unwrap();
        assert!(bytes.starts_with(b"%PDF-"));
        let doc = pdf_document::reader::PdfReader
            .read_from_bytes(bytes, None)
            .unwrap();
        assert_eq!(doc.page_count(), 1);
    }
}
