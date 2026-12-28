//! The lines of selected text.

use pdf_canvas::text::TextGlyph;
use pdf_graphics::{
    quad::Quad,
    rect::Rect,
    size::Size,
    viewport::{PageViewport, ViewportError},
};

use crate::line_frame::LineFrame;

/// Fraction of the shorter glyph's height two glyphs must share across the line to be on one
/// line. Half tolerates superscripts and mixed font sizes while separating wrapped lines,
/// whose ascender-to-descender cells touch or overlap only slightly.
const SAME_LINE_OVERLAP: f32 = 0.5;
/// The widest gap within the quad of a line, in fractions of the line's height. Wider ones
/// separate columns and table cells.
const WIDEST_GAP: f32 = 2.0;

/// The selected lines of one page.
#[derive(Debug, Clone, PartialEq)]
pub struct SelectedLines {
    /// The number of the page.
    pub page: u32,
    /// The device size the page's layout was recorded at.
    pub device_size: Size,
    /// The areas of the lines in that device space. Each starts where its first glyph does on the
    /// ascender side, and continues along the text, so they turn with it. Lines are divided at
    /// wide gaps.
    pub quads: Vec<Quad>,
}

impl SelectedLines {
    /// The areas of the lines in page space, with their corners in the same order.
    ///
    /// # Errors
    /// Fails when `viewport` does not place the page in the device size of the layout, or a
    /// position is not finite.
    pub fn page_quads(&self, viewport: &PageViewport) -> Result<Vec<Quad>, ViewportError> {
        if viewport.device_size() != self.device_size {
            return Err(ViewportError::DeviceSizeMismatch);
        }
        let quads = self.quads.iter().map(|quad| {
            let mut corners = quad.corners;
            for corner in &mut corners {
                *corner = viewport.map_device_point(*corner)?;
            }
            Ok(Quad { corners })
        });
        quads.collect()
    }
}

/// Whether two extents in the frame of one line overlap too little across it to be on that line.
pub(crate) fn is_other_line(previous: &Rect, current: &Rect) -> bool {
    let overlap = previous.bottom.min(current.bottom) - previous.top.max(current.top);
    overlap < previous.height().min(current.height()) * SAME_LINE_OVERLAP
}

/// Collects glyphs into the areas of their lines.
#[derive(Default)]
pub(crate) struct LineCollector {
    /// The areas of the finished lines.
    quads: Vec<Quad>,
    /// The line being collected.
    line: Option<CollectedLine>,
}

/// The part of a line collected so far.
struct CollectedLine {
    /// The direction of its first glyph.
    frame: LineFrame,
    /// The area of all glyphs in that frame.
    extent: Rect,
    /// The area of the last glyph in that frame.
    last: Rect,
}

impl CollectedLine {
    /// Adds a glyph with `cell`, which runs along `frame`, unless it is not on this line.
    fn add(&mut self, cell: &Quad, frame: &LineFrame) -> bool {
        if !self.frame.is_parallel_to(frame) {
            return false;
        }
        let Some(glyph) = self.frame.extent(cell) else {
            return false;
        };
        let after = glyph.left - self.extent.right;
        let before = self.extent.left - glyph.right;
        let widest = self.extent.height() * WIDEST_GAP;
        if after.max(before) > widest || is_other_line(&self.last, &glyph) {
            return false;
        }
        self.extent = self.extent.union(&glyph);
        self.last = glyph;
        true
    }
}

impl LineCollector {
    /// Adds the next glyph. White space only counts between other glyphs.
    pub(crate) fn add(&mut self, glyph: &TextGlyph) {
        let characters = glyph.unicode.as_slice();
        let is_space = characters.iter().all(|character| character.is_whitespace());
        if is_space && !characters.is_empty() {
            return;
        }
        let Some(frame) = LineFrame::of(&glyph.cell) else {
            return;
        };
        if let Some(line) = &mut self.line
            && line.add(&glyph.cell, &frame)
        {
            return;
        }
        self.finish_line();
        self.line = frame.extent(&glyph.cell).map(|extent| CollectedLine {
            frame,
            extent,
            last: extent,
        });
    }

    /// The areas of the lines, without those that are empty.
    pub(crate) fn finish(mut self) -> Vec<Quad> {
        self.finish_line();
        self.quads
    }

    /// Ends the current line.
    fn finish_line(&mut self) {
        let Some(line) = self.line.take() else {
            return;
        };
        if line.extent.is_valid() {
            self.quads.push(line.frame.quad(line.extent));
        }
    }
}
