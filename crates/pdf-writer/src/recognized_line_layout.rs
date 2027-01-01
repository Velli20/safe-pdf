//! Places for the words of a recognized line on a page.

use pdf_graphics::{geometry::Bounds, point::Point, rect::Rect, transform::Transform};
use unicode_bidi::BidiInfo;

use crate::{
    divided_text::TextClusters,
    error::{WriteError, WriteResult},
    recognized_text::{RecognizedLine, RecognizedWord},
};

/// The gap that is closed between words without a space, in fractions of the line height. Viewers
/// take a gap for a space otherwise.
const WIDEST_CLOSED_GAP: f32 = 1.0;
/// The widest space, in fractions of the line height. Wider gaps are left between columns.
const WIDEST_SPACE: f32 = 1.0;
/// The narrowest space, for words that touch each other.
const NARROWEST_SPACE: f32 = 0.05;

/// A recognized line on a page.
pub(crate) struct RecognizedLineLayout {
    /// Maps coordinates with the line along the horizontal axis to the page.
    pub(crate) line_to_page: Transform,
    /// The lower edge of the line in those coordinates.
    pub(crate) bottom: f32,
    /// The upper edge.
    pub(crate) top: f32,
    /// The words from left to right in those coordinates.
    pub(crate) words: Vec<PlacedRecognition>,
}

/// A word on a line.
pub(crate) struct PlacedRecognition {
    /// Its characters with their marks, from left to right.
    pub(crate) clusters: Vec<String>,
    /// Where it starts on the line.
    pub(crate) start: f32,
    /// Its width.
    pub(crate) width: f32,
    /// The width of the space between it and the one to the right, if there is one.
    pub(crate) space: Option<f32>,
}

/// A word with its bounds on the line.
struct MeasuredWord<'a> {
    /// The word.
    word: &'a RecognizedWord,
    /// The place in the order the words are read.
    index: usize,
    /// The bounds in the coordinates of the line.
    bounds: Rect,
}

impl RecognizedLineLayout {
    /// Places the words of `line`, whose positions `to_page` maps to the page. Words without text
    /// or a width are left out. `None` when there are no others.
    ///
    /// # Errors
    /// Fails when a position is not finite.
    pub(crate) fn new(line: &RecognizedLine, to_page: &Transform) -> WriteResult<Option<Self>> {
        let words = || line.words.iter().enumerate();
        let mut along = Point::new(0.0, 0.0);
        for (_, word) in words() {
            let area = word.area.transformed(to_page);
            if !area.is_finite() {
                return Err(WriteError::InvalidPlacement);
            }
            let [start, end, ..] = area.corners;
            along.x += end.x - start.x;
            along.y += end.y - start.y;
        }
        let length = along.x.hypot(along.y);
        if !length.is_normal() {
            return Ok(None);
        }
        let Point { x, y } = Point::new(along.x / length, along.y / length);
        let line_to_page = Transform::from_row(x, y, -y, x, 0.0, 0.0);
        let to_line = Transform::from_row(x, -y, y, x, 0.0, 0.0).post_concatenated(to_page);

        let measured = words().filter_map(|(index, word)| {
            let bounds = word.area.transformed(&to_line).bounds()?;
            let is_shown = bounds.is_valid() && !word.text.trim().is_empty();
            is_shown.then_some(MeasuredWord {
                word,
                index,
                bounds,
            })
        });
        let mut measured: Vec<_> = measured.collect();
        measured.sort_by(|first, second| first.bounds.left.total_cmp(&second.bounds.left));
        let extents = measured.iter().map(|word| word.bounds);
        let Some(extent) = extents.reduce(|line, word| line.union(&word)) else {
            return Ok(None);
        };
        let height = extent.height();
        let nexts = measured.iter().skip(1).map(Some).chain([None]);
        let words = measured
            .iter()
            .zip(nexts)
            .map(|(word, next)| word.placed(next, height));
        Ok(Some(Self {
            line_to_page,
            bottom: extent.top,
            top: extent.bottom,
            words: words.collect(),
        }))
    }
}

impl MeasuredWord<'_> {
    /// The word before `next`, on a line with this `height`.
    fn placed(&self, next: Option<&Self>, height: f32) -> PlacedRecognition {
        let mut placed = PlacedRecognition {
            clusters: self.clusters(),
            start: self.bounds.left,
            width: self.bounds.width(),
            space: None,
        };
        let Some(next) = next else {
            return placed;
        };
        let gap = next.bounds.left - self.bounds.right;
        if self.has_space_before(next) {
            placed.space = Some(gap.clamp(NARROWEST_SPACE * height, WIDEST_SPACE * height));
        } else if gap > 0.0 && gap <= WIDEST_CLOSED_GAP * height {
            placed.width += gap;
        }
        placed
    }

    /// Whether a space divides this word and `next`, the one to the right.
    fn has_space_before(&self, next: &Self) -> bool {
        if self.index.abs_diff(next.index) != 1 {
            return true;
        }
        // The one that is read first tells, which is the right one in text from right to left.
        let first = if self.index < next.index { self } else { next };
        first.word.is_followed_by_space
    }

    /// The characters with their marks, from left to right. Other white space becomes single
    /// spaces, and control characters are left out.
    fn clusters(&self) -> Vec<String> {
        let words: Vec<&str> = self.word.text.split_whitespace().collect();
        let mut text = words.join(" ");
        text.retain(|character| !character.is_control());
        let directions = BidiInfo::new(&text, None);
        let mut starts = 0_usize;
        let mut clusters = Vec::new();
        let mut levels = Vec::new();
        for cluster in text.clusters() {
            clusters.push(cluster.to_owned());
            levels.extend(directions.levels.get(starts));
            starts = starts.saturating_add(cluster.len());
        }
        let order = BidiInfo::reorder_visual(&levels);
        let ordered = order.iter().filter_map(|index| clusters.get(*index));
        ordered.cloned().collect()
    }
}
