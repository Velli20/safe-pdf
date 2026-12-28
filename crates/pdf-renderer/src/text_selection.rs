//! Page text hit testing, selection geometry, and Unicode copying.

use pdf_graphics::{point::Point, quad::Quad, rect::Rect};
use std::sync::OnceLock;

use crate::{
    line_frame::LineFrame,
    selected_lines::{LineCollector, is_other_line},
};

pub use pdf_canvas::text::TextGlyph;

/// Ordered text layout for one rendered page size.
#[derive(Debug, Clone, Default)]
pub struct PageTextLayout {
    glyphs: Vec<TextGlyph>,
    /// Built on the first hit test; most recorded layouts are never hit-tested.
    index: OnceLock<SpatialIndex>,
}

/// A bounding-volume hierarchy over the glyphs with valid bounds.
#[derive(Debug, Clone)]
struct SpatialIndex {
    /// Nodes in post-order; children precede their parent.
    nodes: Vec<IndexNode>,
    /// The root node, or `None` when no glyph has valid bounds.
    root: Option<usize>,
}

/// A spatial-index node.
#[derive(Debug, Clone)]
enum IndexNode {
    /// A single glyph.
    Leaf { bounds: Rect, glyph: usize },
    /// Two subtrees and the union of their bounds.
    Branch {
        bounds: Rect,
        left: usize,
        right: usize,
    },
}

/// A glyph with valid bounds, as the index is built from.
#[derive(Debug, Clone, Copy)]
struct IndexEntry {
    glyph: usize,
    bounds: Rect,
}

/// The nearest glyph found so far during a hit test.
#[derive(Debug, Clone, Copy)]
struct NearestGlyph {
    distance: f32,
    glyph: usize,
}

/// A hit-testable text position.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TextHit {
    index: usize,
}

/// A selected inclusive glyph range.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TextSelection {
    start: usize,
    end: usize,
}

/// A selected glyph's bounds and its index in content-stream order.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GlyphBounds {
    /// The glyph's index in [`PageTextLayout::glyphs`].
    pub index: usize,
    /// The glyph's bounds in device space.
    pub bounds: Rect,
}

impl PageTextLayout {
    /// Creates a page text layout from ordered glyph spans.
    pub fn new(glyphs: Vec<TextGlyph>) -> Self {
        Self {
            glyphs,
            index: OnceLock::new(),
        }
    }

    /// Returns all glyph spans in content-stream order.
    pub fn glyphs(&self) -> &[TextGlyph] {
        &self.glyphs
    }

    /// Returns the page's text in content-stream order, with a line break between lines.
    pub fn text(&self) -> String {
        self.selection_from_indices(0, usize::MAX)
            .map(|selection| self.selected_text(selection))
            .unwrap_or_default()
    }

    /// Finds the containing or nearest glyph hit for a device-space point.
    pub fn hit_test(&self, point: Point) -> Option<TextHit> {
        self.index
            .get_or_init(|| SpatialIndex::new(&self.glyphs))
            .hit(point)
            .map(|index| TextHit { index })
    }

    /// Builds a normalized inclusive selection between two hits.
    pub fn selection_between(&self, anchor: TextHit, focus: TextHit) -> Option<TextSelection> {
        self.selection_from_indices(anchor.index, focus.index)
    }

    /// Builds a normalized inclusive selection from glyph indices, clamped to the layout.
    pub(crate) fn selection_from_indices(
        &self,
        anchor: usize,
        focus: usize,
    ) -> Option<TextSelection> {
        let last_index = self.glyphs.len().checked_sub(1)?;
        let start = anchor.min(focus).min(last_index);
        let end = anchor.max(focus).min(last_index);
        Some(TextSelection { start, end })
    }

    /// Returns copied text for a selection.
    pub fn selected_text(&self, selection: TextSelection) -> String {
        let mut result = String::new();
        let mut previous: Option<&TextGlyph> = None;

        for glyph in self.selected_glyphs(selection).map(|(_, glyph)| glyph) {
            if let Some(prev) = previous
                && is_new_line(prev, glyph)
                && !result.ends_with('\n')
            {
                result.push('\n');
            }
            result.extend(glyph.unicode.as_slice());
            previous = Some(glyph);
        }

        result
    }

    /// Iterates the highlight bounds of the selected glyphs that have valid bounds.
    pub fn selection_bounds(&self, selection: TextSelection) -> impl Iterator<Item = GlyphBounds> {
        self.selected_glyphs(selection)
            .filter(|(_, glyph)| glyph.bounds.is_valid())
            .map(|(index, glyph)| GlyphBounds {
                index,
                bounds: glyph.bounds,
            })
    }

    /// Returns the device-space areas of the selected lines, as [`SelectedLines`] describes them.
    ///
    /// [`SelectedLines`]: crate::SelectedLines
    pub fn selected_lines(&self, selection: TextSelection) -> Vec<Quad> {
        let mut lines = LineCollector::default();
        for (_, glyph) in self.selected_glyphs(selection) {
            lines.add(glyph);
        }
        lines.finish()
    }

    /// Iterates the clamped inclusive selection, preserving original glyph indices.
    fn selected_glyphs(
        &self,
        selection: TextSelection,
    ) -> impl Iterator<Item = (usize, &TextGlyph)> {
        let start = selection.start.min(self.glyphs.len());
        let end_exclusive = selection
            .end
            .checked_add(1)
            .map(|end| end.min(self.glyphs.len()))
            .unwrap_or(self.glyphs.len());
        self.glyphs
            .iter()
            .enumerate()
            .skip(start)
            .take(end_exclusive.saturating_sub(start))
    }
}

impl SpatialIndex {
    /// Builds an index over the valid glyph rectangles.
    fn new(glyphs: &[TextGlyph]) -> Self {
        let mut entries: Vec<_> = glyphs
            .iter()
            .enumerate()
            .filter(|(_, g)| g.bounds.is_valid())
            .map(|(glyph, g)| IndexEntry {
                glyph,
                bounds: g.bounds,
            })
            .collect();
        let mut index = Self {
            nodes: Vec::with_capacity(entries.len().saturating_mul(2)),
            root: None,
        };
        index.root = index.build(&mut entries);
        index
    }

    /// Recursively builds a balanced subtree over `entries` and returns its root node.
    fn build(&mut self, entries: &mut [IndexEntry]) -> Option<usize> {
        let bounds = entries
            .iter()
            .map(|entry| entry.bounds)
            .reduce(|a, b| a.union(&b))?;
        let node = if let [entry] = &*entries {
            IndexNode::Leaf {
                bounds,
                glyph: entry.glyph,
            }
        } else {
            if bounds.width() > bounds.height() {
                entries.sort_by(|a, b| a.bounds.left.total_cmp(&b.bounds.left));
            } else {
                entries.sort_by(|a, b| a.bounds.top.total_cmp(&b.bounds.top));
            }
            let mid = entries.len() / 2;
            let (left, right) = entries.split_at_mut(mid);
            IndexNode::Branch {
                bounds,
                left: self.build(left)?,
                right: self.build(right)?,
            }
        };
        let index = self.nodes.len();
        self.nodes.push(node);
        Some(index)
    }

    /// Returns the containing or nearest indexed glyph for a device-space point.
    fn hit(&self, point: Point) -> Option<usize> {
        let mut stack = vec![self.root?];
        let mut best: Option<NearestGlyph> = None;
        while let Some(index) = stack.pop() {
            let Some(node) = self.nodes.get(index) else {
                continue;
            };
            let distance = node.bounds().distance(point);
            if best.is_some_and(|best| distance > best.distance) {
                continue;
            }
            match *node {
                IndexNode::Branch { left, right, .. } => {
                    stack.push(right);
                    stack.push(left);
                }
                IndexNode::Leaf { glyph, .. } => {
                    if best.is_none_or(|best| {
                        distance < best.distance
                            || (distance == best.distance && glyph < best.glyph)
                    }) {
                        best = Some(NearestGlyph { distance, glyph });
                    }
                }
            }
        }
        best.map(|best| best.glyph)
    }
}

impl IndexNode {
    /// Returns the bounds covering this node's glyphs.
    fn bounds(&self) -> Rect {
        match *self {
            Self::Leaf { bounds, .. } | Self::Branch { bounds, .. } => bounds,
        }
    }
}

impl TextHit {
    /// Returns the underlying glyph index in content-stream order.
    pub fn index(self) -> usize {
        self.index
    }
}

/// Detects a line break when two consecutive glyphs barely overlap across the direction of the
/// text, to either side, so wrapped lines and column jumps both start a new line.
fn is_new_line(previous: &TextGlyph, current: &TextGlyph) -> bool {
    if let Some(frame) = LineFrame::of(&previous.cell)
        && let Some(previous) = frame.extent(&previous.cell)
        && let Some(current) = frame.extent(&current.cell)
    {
        return is_other_line(&previous, &current);
    }
    is_other_line(&previous.bounds, &current.bounds)
}

#[cfg(test)]
/// Tests page hit testing, range normalization, and Unicode copying.
mod tests {
    use super::*;
    use std::sync::Arc;

    use pdf_cmap::UnicodeSequence;

    /// Creates a glyph with the supplied Unicode text and bounds.
    fn glyph(text: &str, left: f32, top: f32, right: f32, bottom: f32) -> TextGlyph {
        let bounds = Rect {
            left,
            top,
            right,
            bottom,
        };
        TextGlyph {
            unicode: UnicodeSequence::from_shared(Arc::from(text.chars().collect::<Vec<_>>())),
            bounds,
            cell: Quad::from(bounds),
        }
    }

    #[test]
    /// Checks that a containing glyph takes precedence over nearby glyphs.
    fn hit_test_returns_containing_glyph() {
        let layout = PageTextLayout::new(vec![
            glyph("a", 0.0, 0.0, 10.0, 10.0),
            glyph("b", 12.0, 0.0, 20.0, 10.0),
        ]);

        assert_eq!(
            layout.hit_test(Point::new(13.0, 5.0)).map(TextHit::index),
            Some(1)
        );
    }

    #[test]
    /// Checks that a reverse drag produces an ordered inclusive selection.
    fn selection_between_normalizes_reverse_drag() {
        let layout = PageTextLayout::new(vec![
            glyph("a", 0.0, 0.0, 10.0, 10.0),
            glyph("b", 12.0, 0.0, 20.0, 10.0),
        ]);

        let selection = layout
            .selection_between(TextHit { index: 1 }, TextHit { index: 0 })
            .expect("selection should exist");

        assert_eq!(selection, TextSelection { start: 0, end: 1 });
        assert_eq!(layout.selected_text(selection), "ab");
    }

    #[test]
    /// Checks that oversized indices are clamped to the layout.
    fn selection_from_indices_clamps_to_layout() {
        let layout = PageTextLayout::new(vec![
            glyph("a", 0.0, 0.0, 10.0, 10.0),
            glyph("b", 12.0, 0.0, 20.0, 10.0),
        ]);

        let selection = layout
            .selection_from_indices(usize::MAX, 0)
            .expect("selection should exist");

        assert_eq!(selection, TextSelection { start: 0, end: 1 });
    }

    #[test]
    /// Checks that an empty layout has no selectable range.
    fn selection_from_indices_returns_none_for_empty_layout() {
        let layout = PageTextLayout::new(Vec::new());

        assert_eq!(layout.selection_from_indices(0, 0), None);
    }

    #[test]
    /// Checks that copying across a vertical gap inserts a newline.
    fn selected_text_inserts_newline_between_lines() {
        let layout = PageTextLayout::new(vec![
            glyph("a", 0.0, 0.0, 10.0, 10.0),
            glyph("b", 0.0, 24.0, 10.0, 34.0),
        ]);
        let selection = layout
            .selection_between(TextHit { index: 0 }, TextHit { index: 1 })
            .expect("selection should exist");

        assert_eq!(layout.selected_text(selection), "a\nb");
    }

    #[test]
    /// Checks that copying retains every Unicode scalar in a glyph.
    fn selected_text_preserves_multi_scalar_glyphs() {
        let layout = PageTextLayout::new(vec![glyph("fi", 0.0, 0.0, 10.0, 10.0)]);
        let selection = layout
            .selection_from_indices(0, 0)
            .expect("selection should exist");

        assert_eq!(layout.selected_text(selection), "fi");
    }
}
