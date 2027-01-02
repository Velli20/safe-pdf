//! Page headers, footers and watermarks on existing pages.

use std::{collections::BTreeSet, mem, ops::Range};

use pdf_content_stream::ContentStream;
use pdf_content_stream_operators::variants::PdfOperatorVariant;
use pdf_graphics::rect::Rect;

use crate::{
    content_builder::ContentBuilder,
    content_sections::ContentSections,
    content_splices::ContentSplices,
    document_editor::DocumentEditor,
    drawn_content::DrawnContent,
    error::WriteResult,
    layout_area::ContentArea,
    layout_block::BlockMeasurer,
    layout_page_bands::{PageBands, PageNumber},
    page_editor::{PageEditor, PageEntries, PageLayer},
    resource_builder::UsedResources,
    stamp::Stamp,
    watermark::Watermark,
};

/// A stamp in the content of a page.
struct PlacedStamp {
    /// What it is.
    stamp: Stamp,
    /// The operators from its begin to its end.
    operators: Range<usize>,
}

/// The stamps of a page with the content they are in.
struct StampedPage {
    /// The page.
    page: PageEntries,
    /// The content.
    content: ContentStream,
    /// The stamps, in drawing order.
    stamps: Vec<PlacedStamp>,
}

impl DocumentEditor {
    /// Draws the header and footer that `bands` returns for each of `pages` over it. `name` tells
    /// them apart from others in [`Self::stamps`].
    ///
    /// `bands` gets the number and count of pages in the document. Each edge of `margins` is the
    /// space between that edge of the displayed page and the content. The header and footer have
    /// to fit above and below. They cover what the page shows there already.
    ///
    /// # Errors
    /// Fails without changing anything when there is no page at one of the indices, a header or
    /// footer does not fit in its margin or contains a page break, a font is not one of the
    /// document, or `bands` fails.
    pub fn add_page_bands(
        &mut self,
        pages: &BTreeSet<usize>,
        name: &str,
        margins: &Rect,
        mut bands: impl FnMut(PageNumber) -> WriteResult<PageBands>,
    ) -> WriteResult<()> {
        let mut edited = self.clone();
        let count = edited.pages()?.tree.pages().len();
        for index in pages {
            let bands = bands(PageNumber {
                number: index.saturating_add(1),
                count,
            })?;
            let displayed = edited.pages()?.displayed_box(*index)?;
            let area = ContentArea::within(&displayed, margins)?;
            let fonts = edited.assets().fonts.clone();
            let bands = BlockMeasurer { fonts: &fonts }.measure_bands(&bands, &area)?;
            edited
                .pages()?
                .draw_layer(*index, PageLayer::Above, |canvas| {
                    bands.draw_named(name, &area, canvas)
                })?;
        }
        *self = edited;
        Ok(())
    }

    /// Draws `watermark` on each of `pages`, which share its content.
    ///
    /// # Errors
    /// Fails without changing anything when there is no page at one of the indices, the watermark
    /// has no extent, or one of its fonts or its image is not one of the document.
    pub fn add_watermark(
        &mut self,
        pages: &BTreeSet<usize>,
        watermark: &Watermark,
    ) -> WriteResult<()> {
        let mut edited = self.clone();
        let drawn = watermark.draw(edited.assets())?;
        for index in pages {
            let displayed = edited.pages()?.displayed_box(*index)?;
            let layer = if watermark.is_behind {
                PageLayer::Below
            } else {
                PageLayer::Above
            };
            edited.pages()?.draw_layer(*index, layer, |canvas| {
                drawn.place(watermark, &displayed, canvas)
            })?;
        }
        *self = edited;
        Ok(())
    }

    /// The page headers, footers and watermarks of the page at `index` that are marked as such, in
    /// drawing order.
    ///
    /// Other software marks them in the same way, but without a name. Left out are those in form
    /// XObjects and those that what follows depends on, which [`Self::remove_stamps`] could not
    /// remove either.
    ///
    /// # Errors
    /// Fails when there is no such page or its content cannot be read.
    pub fn stamps(&mut self, index: usize) -> WriteResult<Vec<Stamp>> {
        let page = StampedPage::read(&self.pages()?, index)?;
        Ok(page.stamps.into_iter().map(|placed| placed.stamp).collect())
    }

    /// Removes the stamps of the page at `index` that `is_removed` returns `true` for, and returns
    /// how many there were. They are those that [`Self::stamps`] returns.
    ///
    /// # Errors
    /// Fails without changing anything when there is no such page, or its content cannot be read
    /// or written.
    pub fn remove_stamps(
        &mut self,
        index: usize,
        is_removed: impl FnMut(&Stamp) -> bool,
    ) -> WriteResult<usize> {
        let editor = self.pages()?;
        StampedPage::read(&editor, index)?.remove(editor, is_removed)
    }
}

impl StampedPage {
    /// Reads the page at `index`.
    fn read(editor: &PageEditor<'_>, index: usize) -> WriteResult<Self> {
        let page = editor.entries(index)?;
        let reader = editor.document.reader();
        let content: Option<ContentStream> = reader.optional(&page.entries, b"Contents")?;
        let content = content.unwrap_or_default();
        let operators = &content.operators;
        let sections = ContentSections::read(operators, &page.resources, &reader);
        let stamps = sections.marked.into_iter().filter_map(|marked| {
            let placed = PlacedStamp {
                stamp: marked.stamp?,
                operators: marked.section.start..marked.section.end?.saturating_add(1),
            };
            placed.is_self_contained(operators).then_some(placed)
        });
        Ok(Self {
            stamps: stamps.collect(),
            content,
            page,
        })
    }

    /// Removes the stamps that `is_removed` returns `true` for, and returns their number.
    fn remove(
        mut self,
        editor: PageEditor<'_>,
        mut is_removed: impl FnMut(&Stamp) -> bool,
    ) -> WriteResult<usize> {
        self.stamps.retain(|placed| is_removed(&placed.stamp));
        if self.stamps.is_empty() {
            return Ok(0);
        }
        let operators = &self.content.operators;
        let mut splices = ContentSplices::new(operators);
        let mut released = UsedResources::default();
        for PlacedStamp {
            operators: placed, ..
        } in &self.stamps
        {
            splices.replace(placed.clone(), ContentBuilder::default());
            released.extend(operators.get(placed.clone()).unwrap_or_default());
        }
        let content = splices.encode()?;

        let mut resources = mem::take(&mut self.page.resources);
        if !resources.lends_resources(editor.document) {
            let kept = UsedResources::of(&ContentStream::parse(&content).operators);
            resources.release(&released, &kept);
        }
        let edited = DrawnContent {
            operators: content.into(),
            resources,
        };
        self.page.replace_content(editor.document, edited)?;
        Ok(self.stamps.len())
    }
}

impl PlacedStamp {
    /// Whether everything the stamp does is undone before its end, so that what follows looks the
    /// same without it. It is among `operators`.
    fn is_self_contained(&self, operators: &[PdfOperatorVariant]) -> bool {
        let inner = operators.get(self.operators.clone()).unwrap_or_default();
        let mut depth = 0_usize;
        for operator in inner {
            match operator {
                PdfOperatorVariant::SaveGraphicsState => depth = depth.saturating_add(1),
                PdfOperatorVariant::RestoreGraphicsState => {
                    let Some(outer) = depth.checked_sub(1) else {
                        return false;
                    };
                    depth = outer;
                }
                PdfOperatorVariant::BeginMarkedContent { .. }
                | PdfOperatorVariant::BeginMarkedContentWithProps(_)
                | PdfOperatorVariant::EndMarkedContent => {}
                _ if depth == 0 => return false,
                _ => {}
            }
        }
        depth == 0
    }
}
