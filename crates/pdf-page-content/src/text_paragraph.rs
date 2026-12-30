//! Paragraphs of text.

use pdf_graphics::{TextAlignment, rect::Rect};

use crate::list_marker::ListMarker;

/// Paragraphs below each other.
#[derive(Debug, Clone)]
pub struct TextColumn {
    /// The extent in page space, including parts that are clipped.
    pub bounds: Rect,
    /// The paragraphs, from the first to the last.
    pub paragraphs: Vec<TextParagraph>,
}

/// Lines that belong together, and how they are set.
///
/// Rows start on the left, or on the right when the text is read from right to left. Those of
/// vertical text start at the top.
#[derive(Debug, Clone)]
pub struct TextParagraph {
    /// The rows, from the first to the last.
    pub rows: Vec<ParagraphRow>,
    /// The extent in page space, including parts that are clipped.
    pub bounds: Rect,
    /// Whether most of the text is read from right to left.
    pub is_right_to_left: bool,
    /// How the rows fill the width: [`Start`](TextAlignment::Start),
    /// [`Center`](TextAlignment::Center), [`End`](TextAlignment::End) or
    /// [`Justify`](TextAlignment::Justify). `None` when they do not tell, as a single one.
    /// Justified text of two rows can look as if it is set against one side.
    pub alignment: Option<TextAlignment>,
    /// The distance between baselines, in points; `None` for a single row.
    pub line_spacing: Option<f32>,
    /// How much farther in the first row starts than the others, in points. It is negative when
    /// the others start farther in, as in lists, and zero when the rows share no edge.
    pub first_line_indent: f32,
    /// The bullet or number that the paragraph starts with. Those of text that runs from right to
    /// left are not found.
    pub marker: Option<ListMarker>,
}

/// The text on one baseline of a paragraph.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParagraphRow {
    /// The indices of its lines among those of the page, from the start of the row. There are
    /// several when wide gaps divide it, as after a bullet. Text that is drawn twice, as to look
    /// bold, is among them twice.
    pub lines: Vec<usize>,
}
