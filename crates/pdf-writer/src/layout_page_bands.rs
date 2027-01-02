//! Page headers and footers.

use pdf_graphics::point::Point;

use crate::{
    content_canvas::ContentCanvas,
    error::{WriteError, WriteResult},
    layout_area::ContentArea,
    layout_area::TOLERANCE,
    layout_block::{BlockMeasurer, MeasuredContent},
    layout_drawing::{ContentDrawing, PageCanvas, Tagging},
    layout_flow::Block,
    layout_link::PageMarks,
    stamp::{Stamp, StampKind},
};

/// The place of a page among those of a flow.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PageNumber {
    /// The number of the page, from 1.
    pub number: usize,
    /// The number of pages.
    pub count: usize,
}

/// What is shown in the margins above and below the content of a page. It is not part of the
/// logical structure, and links in it cannot be clicked.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct PageBands {
    /// What the top margin shows, from top to bottom. Page breaks are not allowed.
    pub header: Vec<Block>,
    /// What the bottom margin shows, from top to bottom. Page breaks are not allowed.
    pub footer: Vec<Block>,
    /// The space between them and the edges of the displayed page, in points.
    pub distance: f32,
}

/// A header or footer with known dimensions.
struct MeasuredBand<'a> {
    /// Which of them it is.
    kind: StampKind,
    /// The content.
    content: MeasuredContent<'a>,
    /// The distance of its top from the bottom edge of the displayed page.
    top: f32,
}

impl MeasuredBand<'_> {
    /// Draws the band on a page with the content area `area`.
    ///
    /// # Errors
    /// Fails when a font is not one of the document.
    fn draw(&self, area: &ContentArea, page: &mut PageCanvas<'_, '_>) -> WriteResult<()> {
        let origin = Point::new(area.left, self.top);
        ContentDrawing::new(&self.content, Tagging::Artifact).draw_whole(origin, page)
    }
}

/// The header and footer of a page with known dimensions.
pub(crate) struct MeasuredBands<'a> {
    /// Those that show anything.
    bands: Vec<MeasuredBand<'a>>,
}

impl BlockMeasurer<'_> {
    /// Measures `bands` in the margins around `area`.
    ///
    /// # Errors
    /// Fails when one does not fit, contains a page break, or has an invalid block.
    pub(crate) fn measure_bands<'b>(
        &self,
        bands: &'b PageBands,
        area: &ContentArea,
    ) -> WriteResult<MeasuredBands<'b>> {
        let distance = bands.distance;
        let mut measured = Vec::new();
        if !bands.header.is_empty() {
            let content = self.measure_band(&bands.header, area, area.margins.top - distance)?;
            measured.push(MeasuredBand {
                kind: StampKind::Header,
                content,
                top: area.top + area.margins.top - distance,
            });
        }
        if !bands.footer.is_empty() {
            let content = self.measure_band(&bands.footer, area, area.margins.bottom - distance)?;
            measured.push(MeasuredBand {
                kind: StampKind::Footer,
                top: distance + content.height(),
                content,
            });
        }
        Ok(MeasuredBands { bands: measured })
    }

    /// Measures `blocks`, which are as wide as `area` and at most `height` high.
    fn measure_band<'b>(
        &self,
        blocks: &'b [Block],
        area: &ContentArea,
        height: f32,
    ) -> WriteResult<MeasuredContent<'b>> {
        if blocks.iter().any(Block::breaks_page) {
            return Err(WriteError::PageBreakInBand);
        }
        let content = self.measure_all(blocks, area.size.width)?;
        if content.height() <= height + TOLERANCE {
            return Ok(content);
        }
        Err(WriteError::ContentTooLarge(
            "a page header or footer is higher than its margin",
        ))
    }
}

impl MeasuredBands<'_> {
    /// Draws the bands on a page with the content area `area`.
    ///
    /// # Errors
    /// Fails when a font is not one of the document.
    pub(crate) fn draw(
        &self,
        area: &ContentArea,
        page: &mut PageCanvas<'_, '_>,
    ) -> WriteResult<()> {
        for band in &self.bands {
            let marks = &mut *page.marks;
            let stamp = Stamp {
                kind: band.kind,
                name: None,
            };
            page.canvas.stamped(&stamp, |canvas| {
                band.draw(area, &mut PageCanvas { canvas, marks })
            })?;
        }
        Ok(())
    }

    /// Draws the bands on an existing page, in its user space, as stamps called `name`.
    ///
    /// # Errors
    /// Fails when a font is not one of the document.
    pub(crate) fn draw_named(
        &self,
        name: &str,
        area: &ContentArea,
        canvas: &mut ContentCanvas<'_>,
    ) -> WriteResult<()> {
        for band in &self.bands {
            let stamp = Stamp {
                kind: band.kind,
                name: Some(name.to_owned()),
            };
            canvas.stamped(&stamp, |canvas| {
                canvas.transform(&area.matrix);
                let marks = &mut PageMarks::default();
                band.draw(area, &mut PageCanvas { canvas, marks })
            })?;
        }
        Ok(())
    }
}
