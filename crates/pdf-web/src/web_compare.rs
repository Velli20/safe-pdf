//! Text and visual pixel comparison of PDF documents for the browser.

use std::collections::BTreeMap;

use num_traits::ToPrimitive;
use pdf_compare::{
    AppearanceTolerance, DocumentDifferences, DocumentText, PageImage, TextComparison,
};
use serde::{Deserialize, Serialize};
use wasm_bindgen::prelude::*;

use crate::{error::WebResult, page_order::PageOrder, page_renderer::WebPageRenderer};

/// Summary counts for a document text comparison.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct WebCompareSummary {
    /// Number of pages in the first ("before") document.
    pub pages_a: usize,
    /// Number of pages in the second ("after") document.
    pub pages_b: usize,
    /// Number of matched page pairs.
    pub matched_pages: usize,
    /// Number of inserted text spans.
    pub insertions: usize,
    /// Number of deleted text spans.
    pub deletions: usize,
    /// Number of moved text blocks.
    pub moved: usize,
    /// Whether both documents contain identical text in the same order.
    pub identical: bool,
}

/// One change entry on a compared page.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct WebTextChange {
    /// Change kind: `"equal"`, `"insert"`, `"delete"`, or `"move"`.
    pub kind: &'static str,
    /// Text involved in the change.
    pub text: String,
}

/// Comparison result for one matched, added, or removed page.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct WebComparedPage {
    /// Zero-based page index in the first document, or `null` if added.
    pub page_a: Option<usize>,
    /// Zero-based page index in the second document, or `null` if removed.
    pub page_b: Option<usize>,
    /// Page status: `"changed"`, `"same"`, `"added"`, or `"removed"`.
    pub status: &'static str,
    /// Text changes associated with this page.
    pub changes: Vec<WebTextChange>,
}

/// Complete JSON report returned by `WebDocument::compare_text`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct WebTextComparisonReport {
    /// Document-wide summary counts.
    pub summary: WebCompareSummary,
    /// Per-page alignment and text differences.
    pub pages: Vec<WebComparedPage>,
}

/// Optional tolerance settings passed to `compare_page_images`.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct WebAppearanceTolerance {
    /// Maximum per-channel RGB difference ignored (0–255, default `24`).
    pub color: Option<u8>,
    /// Pixel neighborhood radius for edge anti-aliasing tolerance (default `1`).
    pub distance: Option<u8>,
}

/// One bounding region of differing pixels in `compare_page_images`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct WebDiffRegion {
    /// Left edge in pixels.
    pub x: usize,
    /// Top edge in pixels.
    pub y: usize,
    /// Region width in pixels.
    pub width: usize,
    /// Region height in pixels.
    pub height: usize,
}

/// Result returned by `compare_page_images` as JSON.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct WebImageComparisonReport {
    /// Whether no pixels differed and page dimensions matched within tolerance.
    pub same: bool,
    /// Number of differing pixels.
    pub changed_pixels: usize,
    /// Total pixel area compared (`max(w_a, w_b) * max(h_a, h_b)`).
    pub total_pixels: usize,
    /// Percentage of pixels that differed (`0.0` to `100.0`).
    pub diff_percent: f64,
    /// Bounding boxes covering differing regions.
    pub regions: Vec<WebDiffRegion>,
}

/// Extracts [`DocumentText`] for all pages currently in `order`.
pub(crate) fn extract_document_text(
    renderer: &WebPageRenderer,
    order: &PageOrder,
) -> WebResult<DocumentText> {
    let mut text = DocumentText::default();
    for &page_number in order.numbers() {
        let page_text = renderer.page_text(page_number)?;
        text.add_page(&page_text);
    }
    Ok(text)
}

/// Runs [`TextComparison`] on `before` and `after` and builds the JSON-serializable report.
pub(crate) fn compare_document_texts(
    before: DocumentText,
    after: DocumentText,
) -> WebTextComparisonReport {
    let pages_a = before.page_count();
    let pages_b = after.page_count();
    let differences = TextComparison::new(before, after).into_differences();
    build_text_report(pages_a, pages_b, &differences)
}

/// Converts [`DocumentDifferences`] into [`WebTextComparisonReport`].
fn build_text_report(
    pages_a: usize,
    pages_b: usize,
    differences: &DocumentDifferences,
) -> WebTextComparisonReport {
    let mut changes_by_a: BTreeMap<usize, Vec<WebTextChange>> = BTreeMap::new();
    let mut changes_by_b: BTreeMap<usize, Vec<WebTextChange>> = BTreeMap::new();
    let mut insertions = 0_usize;
    let mut deletions = 0_usize;

    for diff in &differences.text {
        if !diff.before.is_empty() {
            deletions = deletions.saturating_add(1);
            let page = diff.before.areas.first().map_or(0, |area| area.page);
            changes_by_a.entry(page).or_default().push(WebTextChange {
                kind: "delete",
                text: diff.before.text.clone(),
            });
        }
        if !diff.after.is_empty() {
            insertions = insertions.saturating_add(1);
            let page = diff.after.areas.first().map_or(0, |area| area.page);
            changes_by_b.entry(page).or_default().push(WebTextChange {
                kind: "insert",
                text: diff.after.text.clone(),
            });
        }
    }

    for moved in &differences.moved {
        let page = moved.after.areas.first().map_or(0, |area| area.page);
        let text = if moved.after.text.is_empty() {
            moved.before.text.clone()
        } else {
            moved.after.text.clone()
        };
        changes_by_b
            .entry(page)
            .or_default()
            .push(WebTextChange { kind: "move", text });
    }

    let mut pages = Vec::with_capacity(
        differences
            .pages
            .pairs
            .len()
            .saturating_add(differences.pages.removed.len())
            .saturating_add(differences.pages.added.len()),
    );

    for pair in &differences.pages.pairs {
        let mut changes = changes_by_a.remove(&pair.before).unwrap_or_default();
        changes.extend(changes_by_b.remove(&pair.after).unwrap_or_default());
        let status = if changes.is_empty() {
            "same"
        } else {
            "changed"
        };
        pages.push(WebComparedPage {
            page_a: Some(pair.before),
            page_b: Some(pair.after),
            status,
            changes,
        });
    }

    for &removed in &differences.pages.removed {
        let changes = changes_by_a.remove(&removed).unwrap_or_default();
        pages.push(WebComparedPage {
            page_a: Some(removed),
            page_b: None,
            status: "removed",
            changes,
        });
    }

    for &added in &differences.pages.added {
        let changes = changes_by_b.remove(&added).unwrap_or_default();
        pages.push(WebComparedPage {
            page_a: None,
            page_b: Some(added),
            status: "added",
            changes,
        });
    }

    pages.sort_by_key(|entry| {
        (
            entry.page_a.unwrap_or(usize::MAX),
            entry.page_b.unwrap_or(usize::MAX),
        )
    });

    WebTextComparisonReport {
        summary: WebCompareSummary {
            pages_a,
            pages_b,
            matched_pages: differences.pages.pairs.len(),
            insertions,
            deletions,
            moved: differences.moved.len(),
            identical: differences.is_same_text(),
        },
        pages,
    }
}

/// Compares two RGBA page images pixel-by-pixel with anti-aliasing tolerance.
///
/// `tolerance_json` is an optional JSON object `{ "color"?: number, "distance"?: number }`.
/// Returns JSON `{ same, changed_pixels, total_pixels, diff_percent, regions: [{ x, y, width, height }] }`.
#[wasm_bindgen]
pub fn compare_page_images(
    a_rgba: &[u8],
    a_width: usize,
    a_height: usize,
    b_rgba: &[u8],
    b_width: usize,
    b_height: usize,
    tolerance_json: Option<String>,
) -> Result<String, JsError> {
    let report = compare_page_images_inner(
        a_rgba,
        a_width,
        a_height,
        b_rgba,
        b_width,
        b_height,
        tolerance_json.as_deref(),
    )
    .map_err(|err| JsError::new(&err.to_string()))?;
    serde_json::to_string(&report).map_err(|err| JsError::new(&err.to_string()))
}

/// Rust-callable implementation of [`compare_page_images`].
pub(crate) fn compare_page_images_inner(
    a_rgba: &[u8],
    a_width: usize,
    a_height: usize,
    b_rgba: &[u8],
    b_width: usize,
    b_height: usize,
    tolerance_json: Option<&str>,
) -> WebResult<WebImageComparisonReport> {
    let parsed: WebAppearanceTolerance = match tolerance_json {
        None => WebAppearanceTolerance::default(),
        Some(text) if text.trim().is_empty() => WebAppearanceTolerance::default(),
        Some(text) => serde_json::from_str(text)?,
    };
    let defaults = AppearanceTolerance::default();
    let tolerance = AppearanceTolerance {
        color: parsed.color.unwrap_or(defaults.color),
        distance: parsed.distance.unwrap_or(defaults.distance),
    };
    let before = PageImage::new(a_width, a_height, a_rgba)?;
    let after = PageImage::new(b_width, b_height, b_rgba)?;
    let diff = tolerance.compare(&before, &after);
    let width = a_width.max(b_width);
    let height = a_height.max(b_height);
    let total_pixels = width.saturating_mul(height);
    let diff_percent = if total_pixels == 0 {
        0.0
    } else {
        let changed = diff.pixels.to_f64().unwrap_or(0.0);
        let total = total_pixels.to_f64().unwrap_or(1.0);
        ((changed / total) * 10000.0).round() / 100.0
    };
    let same = diff.is_empty();
    let changed_pixels = diff.pixels;
    let regions = diff
        .areas
        .into_iter()
        .map(|rect| WebDiffRegion {
            x: rect.left,
            y: rect.top,
            width: rect.right.saturating_sub(rect.left),
            height: rect.bottom.saturating_sub(rect.top),
        })
        .collect();
    Ok(WebImageComparisonReport {
        same,
        changed_pixels,
        total_pixels,
        diff_percent,
        regions,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compare_page_images_detects_identical_and_changed_pixels() {
        let white = vec![255_u8; 4 * 4 * 4];
        let same = compare_page_images_inner(&white, 4, 4, &white, 4, 4, None).unwrap();
        assert!(same.same);
        assert_eq!(same.changed_pixels, 0);
        assert_eq!(same.total_pixels, 16);
        assert!(same.regions.is_empty());

        let mut modified = white.clone();
        if let Some(first_pixel) = modified.get_mut(..3) {
            first_pixel.fill(0);
        }
        let diff = compare_page_images_inner(&white, 4, 4, &modified, 4, 4, None).unwrap();
        assert!(!diff.same);
        assert_eq!(diff.changed_pixels, 1);
        assert!(!diff.regions.is_empty());
    }

    #[test]
    fn compare_document_texts_detects_edits_between_versions() {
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

        let pdf_a = create_pdf_from_markdown_inner(
            "# Release Plan\n\nRevenue target is 10 million dollars.\n",
            None,
            &mut FixedEntropy,
        )
        .unwrap();
        let pdf_b = create_pdf_from_markdown_inner(
            "# Release Plan\n\nRevenue target is 14 million dollars.\n\nNew section added.\n",
            None,
            &mut FixedEntropy,
        )
        .unwrap();
        let doc_a = Arc::new(
            pdf_document::reader::PdfReader
                .read_from_bytes(pdf_a, None)
                .unwrap(),
        );
        let doc_b = Arc::new(
            pdf_document::reader::PdfReader
                .read_from_bytes(pdf_b, None)
                .unwrap(),
        );
        let ren_a = WebPageRenderer::new(PdfRenderer::new(Arc::clone(&doc_a)));
        let ren_b = WebPageRenderer::new(PdfRenderer::new(Arc::clone(&doc_b)));
        let text_a = extract_document_text(&ren_a, &PageOrder::unchanged(1)).unwrap();
        let text_b = extract_document_text(&ren_b, &PageOrder::unchanged(1)).unwrap();
        let report = compare_document_texts(text_a, text_b);
        assert!(!report.summary.identical);
        assert_eq!(report.summary.pages_a, 1);
        assert_eq!(report.summary.pages_b, 1);
        assert_eq!(report.summary.matched_pages, 1);
        assert!(report.summary.insertions > 0);
        assert!(report.summary.deletions > 0);
    }
}
