//! Text selection spanning the pages of a document, versioned with revisions.
//!
//! Each page's [`PageTextLayout`] is installed under a layout revision. A selection is
//! a [`SelectionSpan`] between two glyphs, possibly on different pages, and every
//! change advances a selection revision so a host can redraw only pages that changed:
//! ```no_run
//! use std::sync::Arc;
//! use pdf_graphics::size::Size;
//! use pdf_renderer::{DocumentTextSelection, PageTextLayout, TextSelectionResult};
//! /// Installs a page layout and retrieves its initial selection geometry.
//! fn install(
//!     selection: &mut DocumentTextSelection,
//!     layout: Arc<PageTextLayout>,
//! ) -> TextSelectionResult<()> {
//!     selection.install_layout(0, 1, Size::new(800.0, 1000.0), layout)?;
//!     let _updates = selection.updates(&[0], None)?;
//!     Ok(())
//! }
//! ```

use crate::{
    selected_lines::SelectedLines,
    text_selection::{PageTextLayout, TextSelection},
};
use pdf_graphics::{point::Point, rect::Rect, size::Size};
use std::sync::Arc;
use thiserror::Error;

/// Errors produced while managing document text selection.
#[derive(Debug, Error)]
pub enum TextSelectionError {
    /// The page number is not below the document's page count.
    #[error("page {0} is not in the document")]
    UnknownPage(u32),
    /// A layout's device size is not finite and positive.
    #[error("text layout device size must be finite and positive")]
    InvalidDeviceSize,
    /// A hit-test point has a non-finite coordinate.
    #[error("selection point is not finite")]
    NonFinitePoint,
    /// A selection endpoint names a glyph past the end of its page's layout.
    #[error("glyph index is outside the page's text layout")]
    GlyphOutOfRange,
    /// The page has no text layout, because none was installed or it was evicted.
    #[error("page {0} has no installed text layout")]
    LayoutUnavailable(u32),
    /// A layout or endpoint revision is older than the installed layout's.
    #[error("stale text layout revision")]
    StaleRevision,
    /// A different layout is already installed under the same revision.
    #[error("a different text layout is installed at this revision")]
    ConflictingLayout,
    /// The current selection was invalidated by a layout change and must be reselected.
    #[error("text selection was invalidated by a layout change")]
    SelectionInvalidated,
    /// The requested selection revision has not been issued yet.
    #[error("selection revision {0} has not been issued")]
    FutureRevision(u32),
    /// A revision or glyph index does not fit in 32 bits.
    #[error("text selection resource limit exceeded")]
    ResourceLimit,
}

/// Result returned by document text-selection operations.
pub type TextSelectionResult<T> = Result<T, TextSelectionError>;

/// A selection endpoint: one glyph of one page's layout revision.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SelectionPoint {
    /// The number of the page, which it keeps when pages are reordered.
    pub page: u32,
    /// Revision of the layout `glyph_index` refers to.
    pub layout_revision: u32,
    /// Index into [`PageTextLayout::glyphs`]; the glyph itself is selected.
    pub glyph_index: u32,
}

impl SelectionPoint {
    /// Returns the glyph index as a layout index.
    fn glyph(&self) -> usize {
        usize::try_from(self.glyph_index).unwrap_or(usize::MAX)
    }
}

/// A selection between two endpoints, keeping the direction it was made in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SelectionSpan {
    /// Where the selection started.
    pub anchor: SelectionPoint,
    /// Where the selection currently ends.
    pub focus: SelectionPoint,
}

/// A selection with the pages it covers.
#[derive(Debug, PartialEq)]
struct CoveredSpan {
    /// The endpoint that comes first in the order of the pages.
    start: SelectionPoint,
    /// The endpoint that comes last.
    end: SelectionPoint,
    /// The covered pages, in order.
    pages: Vec<u32>,
}

impl CoveredSpan {
    /// Returns the part of the selection on `page`, which must be one of the covered pages.
    fn selection_on(&self, page: u32, layout: &PageTextLayout) -> Option<TextSelection> {
        let first = if page == self.start.page {
            self.start.glyph()
        } else {
            0
        };
        let last = if page == self.end.page {
            self.end.glyph()
        } else {
            usize::MAX
        };
        layout.selection_from_indices(first, last)
    }
}

/// One highlighted glyph.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SelectionHighlight {
    /// The glyph's index in its page layout, stable across selection changes.
    pub key: u32,
    /// The glyph's bounds in the layout's device space.
    pub bounds: Rect,
}

/// The highlights of one page whose selection changed.
pub struct SelectionBatch {
    page: u32,
    layout_revision: u32,
    selection_revision: u32,
    device_size: Size,
    highlights: Vec<SelectionHighlight>,
}

impl SelectionBatch {
    /// Returns the affected document page.
    pub fn page(&self) -> u32 {
        self.page
    }

    /// Returns the layout revision used to produce the geometry.
    pub fn layout_revision(&self) -> u32 {
        self.layout_revision
    }

    /// Returns the selection revision represented by this batch.
    pub fn selection_revision(&self) -> u32 {
        self.selection_revision
    }

    /// Returns the device size the layout was recorded at.
    pub fn device_size(&self) -> Size {
        self.device_size
    }

    /// Returns the page's highlights; an empty batch clears the page's highlights.
    pub fn highlights(&self) -> &[SelectionHighlight] {
        &self.highlights
    }
}

/// A page's installed layout and its part of the current selection.
struct PageSlot {
    revision: u32,
    device_size: Size,
    /// `None` once the layout is evicted; the revision stays to order reinstalls.
    layout: Option<Arc<PageTextLayout>>,
    selection: Option<TextSelection>,
    /// Selection revision at which this page's highlights last changed.
    last_changed_revision: u32,
}

impl PageSlot {
    /// Sets the page's selection, recording `revision` when it changes.
    fn set_selection(&mut self, selection: Option<TextSelection>, revision: u32) {
        if self.selection != selection {
            self.selection = selection;
            self.last_changed_revision = revision;
        }
    }

    /// Returns the page's highlights at `selection_revision`.
    fn batch(&self, page: u32, selection_revision: u32) -> TextSelectionResult<SelectionBatch> {
        let highlights = match self.selection {
            Some(selection) => self
                .layout
                .iter()
                .flat_map(|layout| layout.selection_bounds(selection))
                .map(|glyph| {
                    Ok(SelectionHighlight {
                        key: u32::try_from(glyph.index)
                            .map_err(|_| TextSelectionError::ResourceLimit)?,
                        bounds: glyph.bounds,
                    })
                })
                .collect::<TextSelectionResult<_>>()?,
            None => Vec::new(),
        };
        Ok(SelectionBatch {
            page,
            layout_revision: self.revision,
            selection_revision,
            device_size: self.device_size,
            highlights,
        })
    }
}

/// A page whose layout is installed.
struct InstalledPage<'a> {
    revision: u32,
    device_size: Size,
    layout: &'a PageTextLayout,
    selection: Option<TextSelection>,
}

/// The document's selection.
#[derive(Debug, PartialEq)]
enum SelectionState {
    /// Nothing is selected.
    Empty,
    /// A selection over installed layouts.
    Active(CoveredSpan),
    /// A layout the selection covered was replaced or evicted.
    Invalidated,
}

/// Text selection over the pages of one document.
///
/// Layouts are installed per page in device coordinates and kept across display zoom.
/// Selecting never renders: hit testing, highlights and copied text all come from the
/// installed [`PageTextLayout`]s.
pub struct DocumentTextSelection {
    /// The layouts by page number.
    pages: Vec<Option<PageSlot>>,
    /// The numbers of the pages, in the order a selection runs through them.
    order: Vec<u32>,
    state: SelectionState,
    revision: u32,
}

impl DocumentTextSelection {
    /// Creates an empty selection for a document of `page_count` pages.
    pub fn new(page_count: u32) -> Self {
        Self {
            pages: (0..page_count).map(|_| None).collect(),
            order: (0..page_count).collect(),
            state: SelectionState::Empty,
            revision: 0,
        }
    }

    /// Makes selections run through the pages with the numbers in `order`. Pages keep their
    /// numbers and layouts, and those not in `order` cannot be selected. Pages added to the
    /// document have the numbers after the known ones.
    ///
    /// Another order than before invalidates the selection.
    pub fn set_page_order(&mut self, order: &[u32]) -> TextSelectionResult<()> {
        if self.order == order {
            return Ok(());
        }
        // More pages than are listed cannot have been added.
        let limit = self.pages.len().saturating_add(order.len());
        let mut page_count = self.pages.len();
        for page in order {
            let index = usize::try_from(*page)
                .ok()
                .filter(|index| *index < limit)
                .ok_or(TextSelectionError::UnknownPage(*page))?;
            page_count = page_count.max(index.saturating_add(1));
        }
        let next = self.next_revision()?;
        self.pages.resize_with(page_count, || None);
        self.invalidate(next);
        self.order = order.to_vec();
        self.revision = next;
        Ok(())
    }

    /// Installs `page`'s layout under `revision`.
    ///
    /// Reinstalling the same layout at the same revision does nothing. A newer revision
    /// replaces the layout and invalidates a selection covering the page.
    pub fn install_layout(
        &mut self,
        page: u32,
        revision: u32,
        device_size: Size,
        layout: Arc<PageTextLayout>,
    ) -> TextSelectionResult<()> {
        let index = self.index(page)?;
        if !device_size.validate() {
            return Err(TextSelectionError::InvalidDeviceSize);
        }
        if let Some(old) = self.slot(page)? {
            if revision < old.revision {
                return Err(TextSelectionError::StaleRevision);
            }
            if revision == old.revision
                && let Some(current) = &old.layout
            {
                return if Arc::ptr_eq(&layout, current) && device_size == old.device_size {
                    Ok(())
                } else {
                    Err(TextSelectionError::ConflictingLayout)
                };
            }
        }
        let next = self.next_revision()?;
        self.invalidate_page(page, next);
        if let Some(slot) = self.pages.get_mut(index) {
            *slot = Some(PageSlot {
                revision,
                device_size,
                layout: Some(layout),
                selection: None,
                last_changed_revision: next,
            });
        }
        self.revision = next;
        Ok(())
    }

    /// Returns the revision of `page`'s installed layout, or `None` when it has none.
    pub fn installed_revision(&self, page: u32) -> TextSelectionResult<Option<u32>> {
        Ok(self
            .slot(page)?
            .filter(|slot| slot.layout.is_some())
            .map(|slot| slot.revision))
    }

    /// Finds the glyph containing `point`, or the nearest one, in device coordinates.
    pub fn hit_test(&self, page: u32, point: Point) -> TextSelectionResult<Option<SelectionPoint>> {
        if !point.x.is_finite() || !point.y.is_finite() {
            return Err(TextSelectionError::NonFinitePoint);
        }
        let installed = self.installed(page)?;
        installed
            .layout
            .hit_test(point)
            .map(|hit| {
                Ok(SelectionPoint {
                    page,
                    layout_revision: installed.revision,
                    glyph_index: u32::try_from(hit.index())
                        .map_err(|_| TextSelectionError::ResourceLimit)?,
                })
            })
            .transpose()
    }

    /// Replaces the selection, or clears it with `None`, and returns the new selection
    /// revision. Fails without changing anything when an endpoint is stale or a page
    /// the span covers has no layout.
    pub fn select(&mut self, span: Option<SelectionSpan>) -> TextSelectionResult<u32> {
        let state = match span {
            Some(span) => SelectionState::Active(self.cover(span)?),
            None => SelectionState::Empty,
        };
        if self.state == state {
            return Ok(self.revision);
        }
        let span = match &state {
            SelectionState::Active(span) => Some(span),
            SelectionState::Empty | SelectionState::Invalidated => None,
        };
        let next = self.next_revision()?;
        for (page, slot) in (0u32..).zip(&mut self.pages) {
            let Some(slot) = slot else {
                continue;
            };
            let selection = span
                .filter(|span| span.pages.contains(&page))
                .and_then(|span| {
                    let layout = slot.layout.as_deref()?;
                    span.selection_on(page, layout)
                });
            slot.set_selection(selection, next);
        }
        self.state = state;
        self.revision = next;
        Ok(next)
    }

    /// Returns highlights for each distinct page of `visible` whose selection changed
    /// after selection revision `since`, or for every visible page when `since` is `None`.
    pub fn updates(
        &self,
        visible: &[u32],
        since: Option<u32>,
    ) -> TextSelectionResult<Vec<SelectionBatch>> {
        if let Some(since) = since.filter(|since| *since > self.revision) {
            return Err(TextSelectionError::FutureRevision(since));
        }
        let mut batches: Vec<SelectionBatch> = Vec::new();
        for &page in visible {
            let Some(slot) = self.slot(page)? else {
                continue;
            };
            let unchanged = since.is_some_and(|since| slot.last_changed_revision <= since);
            if unchanged || batches.iter().any(|batch| batch.page == page) {
                continue;
            }
            batches.push(slot.batch(page, self.revision)?);
        }
        Ok(batches)
    }

    /// Returns the lines of the selected text on each page it covers, in the order of the pages.
    /// Pages without any are left out.
    pub fn selected_lines(&self) -> TextSelectionResult<Vec<SelectedLines>> {
        let mut pages = Vec::new();
        for &page in self.covered_pages()? {
            let installed = self.installed(page)?;
            let Some(selection) = installed.selection else {
                continue;
            };
            let quads = installed.layout.selected_lines(selection);
            if !quads.is_empty() {
                pages.push(SelectedLines {
                    page,
                    device_size: installed.device_size,
                    quads,
                });
            }
        }
        Ok(pages)
    }

    /// Returns the selected text, with a newline between pages.
    pub fn selected_text(&self) -> TextSelectionResult<String> {
        let pages = self
            .covered_pages()?
            .iter()
            .map(|&page| {
                let installed = self.installed(page)?;
                Ok(installed
                    .selection
                    .map(|selection| installed.layout.selected_text(selection))
                    .unwrap_or_default())
            })
            .collect::<TextSelectionResult<Vec<_>>>()?;
        Ok(pages.join("\n"))
    }

    /// Releases `page`'s layout and invalidates a selection covering the page.
    pub fn evict_page(&mut self, page: u32) -> TextSelectionResult<()> {
        let index = self.index(page)?;
        let next = self.next_revision()?;
        self.invalidate_page(page, next);
        if let Some(Some(slot)) = self.pages.get_mut(index) {
            slot.layout = None;
            slot.selection = None;
            slot.last_changed_revision = next;
        }
        self.revision = next;
        Ok(())
    }

    /// Returns the pages that the selection covers, in order.
    fn covered_pages(&self) -> TextSelectionResult<&[u32]> {
        match &self.state {
            SelectionState::Empty => Ok(&[]),
            SelectionState::Invalidated => Err(TextSelectionError::SelectionInvalidated),
            SelectionState::Active(span) => Ok(&span.pages),
        }
    }

    /// Returns `page`'s index into the page slots.
    fn index(&self, page: u32) -> TextSelectionResult<usize> {
        usize::try_from(page)
            .ok()
            .filter(|index| *index < self.pages.len())
            .ok_or(TextSelectionError::UnknownPage(page))
    }

    /// Returns `page`'s slot, or `None` when no layout was ever installed.
    fn slot(&self, page: u32) -> TextSelectionResult<Option<&PageSlot>> {
        let index = self.index(page)?;
        Ok(self.pages.get(index).and_then(Option::as_ref))
    }

    /// Returns `page`'s installed layout.
    fn installed(&self, page: u32) -> TextSelectionResult<InstalledPage<'_>> {
        let slot = self
            .slot(page)?
            .ok_or(TextSelectionError::LayoutUnavailable(page))?;
        let layout = slot
            .layout
            .as_deref()
            .ok_or(TextSelectionError::LayoutUnavailable(page))?;
        Ok(InstalledPage {
            revision: slot.revision,
            device_size: slot.device_size,
            layout,
            selection: slot.selection,
        })
    }

    /// Returns the next selection revision.
    fn next_revision(&self) -> TextSelectionResult<u32> {
        self.revision
            .checked_add(1)
            .ok_or(TextSelectionError::ResourceLimit)
    }

    /// Finds the pages that `span` covers, once both endpoints are current and every covered
    /// page has a layout.
    fn cover(&self, span: SelectionSpan) -> TextSelectionResult<CoveredSpan> {
        let SelectionSpan { anchor, focus } = span;
        for endpoint in [&anchor, &focus] {
            let installed = self.installed(endpoint.page)?;
            if installed.revision != endpoint.layout_revision {
                return Err(TextSelectionError::StaleRevision);
            }
            if endpoint.glyph() >= installed.layout.glyphs().len() {
                return Err(TextSelectionError::GlyphOutOfRange);
            }
        }
        let anchor_position = self.position(anchor.page)?;
        let focus_position = self.position(focus.page)?;
        let is_forward =
            (anchor_position, anchor.glyph_index) <= (focus_position, focus.glyph_index);
        let (start, end) = if is_forward {
            (anchor, focus)
        } else {
            (focus, anchor)
        };
        let positions = anchor_position.min(focus_position)..=anchor_position.max(focus_position);
        let pages = self.order.get(positions).unwrap_or_default().to_vec();
        for page in &pages {
            self.installed(*page)?;
        }
        Ok(CoveredSpan { start, end, pages })
    }

    /// Returns the position of `page` in the order of the pages.
    fn position(&self, page: u32) -> TextSelectionResult<usize> {
        self.order
            .iter()
            .position(|other| *other == page)
            .ok_or(TextSelectionError::UnknownPage(page))
    }

    /// Invalidates the selection when it covers `page`.
    fn invalidate_page(&mut self, page: u32, next: u32) {
        if matches!(&self.state, SelectionState::Active(span) if span.pages.contains(&page)) {
            self.invalidate(next);
        }
    }

    /// Invalidates the selection if there is one, clearing every page's highlights.
    fn invalidate(&mut self, next: u32) {
        if !matches!(self.state, SelectionState::Active(_)) {
            return;
        }
        self.state = SelectionState::Invalidated;
        for slot in self.pages.iter_mut().flatten() {
            slot.set_selection(None, next);
        }
    }
}

#[cfg(test)]
/// Tests cross-page selection, invalidation, and incremental updates.
mod tests {
    use super::*;
    /// Creates a layout with equally spaced glyphs on one line.
    fn layout(text: &str) -> Arc<PageTextLayout> {
        Arc::new(PageTextLayout::new(
            text.chars()
                .enumerate()
                .map(|(i, c)| {
                    let bounds = Rect {
                        left: f32::from(u16::try_from(i).unwrap()) * 12.0,
                        top: 0.0,
                        right: f32::from(u16::try_from(i).unwrap()) * 12.0 + 10.0,
                        bottom: 10.0,
                    };
                    crate::TextGlyph {
                        unicode: pdf_cmap::UnicodeSequence::from_shared(Arc::from(vec![c])),
                        bounds,
                        cell: bounds.into(),
                    }
                })
                .collect(),
        ))
    }

    /// Creates an endpoint for the initial revision of a page layout.
    fn point(page: u32, index: u32) -> SelectionPoint {
        SelectionPoint {
            page,
            layout_revision: 1,
            glyph_index: index,
        }
    }

    #[test]
    /// Checks reverse cross-page copying and incremental highlight updates.
    fn reverse_cross_page_copy_and_dirty_batches() {
        let mut selection = DocumentTextSelection::new(2);
        selection
            .install_layout(0, 1, Size::new(100.0, 100.0), layout("abc"))
            .unwrap();
        selection
            .install_layout(1, 1, Size::new(100.0, 100.0), layout("de"))
            .unwrap();
        let revision = selection
            .select(Some(SelectionSpan {
                anchor: point(1, 1),
                focus: point(0, 1),
            }))
            .unwrap();
        assert_eq!(selection.selected_text().unwrap(), "bc\nde");
        assert_eq!(selection.updates(&[0, 1], None).unwrap().len(), 2);
        assert!(
            selection
                .updates(&[0, 1], Some(revision))
                .unwrap()
                .is_empty()
        );
        selection.select(None).unwrap();
        let cleared = selection.updates(&[0, 1], Some(revision)).unwrap();
        assert_eq!(cleared.len(), 2);
        assert!(cleared.iter().all(|b| b.highlights.is_empty()));
    }

    #[test]
    /// Checks that eviction invalidates copying and clears dependent highlights.
    fn eviction_invalidates_selection_and_clears_retained_pages() {
        let mut selection = DocumentTextSelection::new(2);
        for page in [0, 1] {
            selection
                .install_layout(page, 1, Size::new(100.0, 100.0), layout("abc"))
                .unwrap();
        }
        let revision = selection
            .select(Some(SelectionSpan {
                anchor: point(0, 0),
                focus: point(1, 2),
            }))
            .unwrap();
        selection.evict_page(1).unwrap();
        assert!(matches!(
            selection.selected_text(),
            Err(TextSelectionError::SelectionInvalidated)
        ));
        assert!(
            selection
                .updates(&[0, 1], Some(revision))
                .unwrap()
                .iter()
                .all(|b| b.highlights.is_empty())
        );
        selection.select(None).unwrap();
        assert_eq!(selection.selected_text().unwrap(), "");
    }

    #[test]
    /// Checks that selection fails when an intermediate page has no layout.
    fn missing_intermediate_layout_is_not_silently_skipped() {
        let mut selection = DocumentTextSelection::new(3);
        for page in [0, 2] {
            selection
                .install_layout(page, 1, Size::new(100.0, 100.0), layout("a"))
                .unwrap();
        }
        assert!(
            selection
                .select(Some(SelectionSpan {
                    anchor: point(0, 0),
                    focus: point(2, 0)
                }))
                .is_err()
        );
    }

    #[test]
    /// Checks that obsolete revisions and invalid glyph indices are rejected.
    fn rejects_stale_or_out_of_bounds_endpoints() {
        let mut selection = DocumentTextSelection::new(1);
        selection
            .install_layout(0, 1, Size::new(100.0, 100.0), layout("a"))
            .unwrap();
        assert!(
            selection
                .select(Some(SelectionSpan {
                    anchor: point(0, 0),
                    focus: point(0, 1)
                }))
                .is_err()
        );
        selection
            .install_layout(0, 2, Size::new(100.0, 100.0), layout("a"))
            .unwrap();
        assert!(
            selection
                .select(Some(SelectionSpan {
                    anchor: point(0, 0),
                    focus: point(0, 0)
                }))
                .is_err()
        );
    }
}
