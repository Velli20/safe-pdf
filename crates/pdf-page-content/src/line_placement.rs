//! Where lines of text are, seen in the direction the text runs in.

use pdf_graphics::{point::Point, rect::Rect, transform::Transform};
use unicode_bidi::{BidiClass, bidi_class};
use unicode_script::{Script, UnicodeScript};

use crate::{
    line_builder::LARGEST_TURN,
    list_marker::ListMarker,
    page_content::PageContent,
    page_object::{PageObject, PageObjectId, PageObjectKind},
    text_line::{LineCharacter, TextLine},
    text_object::{TextGlyph, TextObject},
};

/// How far apart the baselines of text on one row can be, in fractions of the font size.
const ROW_SHIFT: f32 = 0.3;
/// How much larger text of the same paragraph can be.
const LARGEST_RATIO: f32 = 1.08;

/// A coordinate system in which x grows along the lines and y towards the next one.
#[derive(Debug, Clone, Copy)]
pub(crate) struct ReadingFrame {
    /// Maps page space to it, without scaling.
    from_page: Transform,
}

impl ReadingFrame {
    /// The frame of `line`; `None` when it shows nothing visible.
    pub(crate) fn of(content: &PageContent, line: &TextLine) -> Option<Self> {
        let PlacedText { text, to_frame, .. } =
            PlacedText::longest(content, line, &Transform::identity())?;
        let [start, end, ..] = text
            .parameters
            .reading_quad(&Rect::UNIT_RECT, text.writing_mode())
            // Positions far from the origin would round the difference of the corners.
            .transformed(&to_frame.linear())
            .corners;
        let run = Point::new(end.x - start.x, end.y - start.y);
        let length = run.x.hypot(run.y);
        if !length.is_normal() {
            return None;
        }
        let (x, y) = (run.x / length, run.y / length);
        Some(Self {
            from_page: Transform::from_row(x, y, y, -x, 0.0, 0.0),
        })
    }

    /// Whether text of `other` runs in the same direction on the page.
    pub(crate) fn is_parallel(&self, other: &Self) -> bool {
        let (run, other) = (&self.from_page, &other.from_page);
        let cosine = run.sx * other.sx + run.ky * other.ky;
        let sine = run.sx * other.ky - run.ky * other.sx;
        cosine > 0.0 && sine.abs() <= LARGEST_TURN
    }

    /// The cells of those of `characters` that are not spaces, without the spacing after the last
    /// one; `None` when there are no others.
    fn cell_of<'a>(
        &self,
        content: &PageContent,
        characters: impl Iterator<Item = &'a LineCharacter>,
    ) -> Option<Rect> {
        characters
            .filter(|found| !found.character.is_whitespace())
            .filter_map(|found| {
                let position = found.glyph?;
                PlacedText::find(content, position.object, &self.from_page)?.cell(position.glyph)
            })
            .reduce(|all, cell| all.union(&cell))
    }
}

/// A text object of a line.
struct PlacedText<'a> {
    /// The object.
    object: &'a PageObject,
    /// Its text.
    text: &'a TextObject,
    /// Maps the space its glyphs are placed in to the frame.
    to_frame: Transform,
}

impl<'a> PlacedText<'a> {
    /// The text object `id`, in the frame that `from_page` maps to.
    fn find(content: &'a PageContent, id: PageObjectId, from_page: &Transform) -> Option<Self> {
        let object = content.object(id)?;
        let PageObjectKind::Text(text) = &object.kind else {
            return None;
        };
        Some(Self {
            object,
            text,
            to_frame: from_page.post_concatenated(&object.text_to_page(text)),
        })
    }

    /// The text object of `line` that shows the most, which is not a superscript or initial;
    /// `None` when nothing is visible.
    fn longest(content: &'a PageContent, line: &TextLine, from_page: &Transform) -> Option<Self> {
        let length = |text: &Self| text.glyphs().count();
        let objects = line.objects.iter();
        objects
            .filter_map(|id| Self::find(content, *id, from_page))
            .max_by_key(length)
            .filter(|text| length(text) > 0)
    }

    /// The glyphs that are not spaces.
    fn glyphs(&self) -> impl Iterator<Item = &'a TextGlyph> + use<'a> {
        self.text.glyphs.iter().filter(|glyph| {
            let characters = glyph.unicode.as_slice();
            characters.is_empty() || !characters.iter().all(|found| found.is_whitespace())
        })
    }

    /// The cell of the glyph with this `index` in the frame, without the character spacing that
    /// is added after it.
    fn cell(&self, index: usize) -> Option<Rect> {
        let mut cell = self.to_frame.map_rect(&self.text.glyphs.get(index)?.cell);
        if self.text.is_horizontal() {
            let parameters = &self.text.parameters;
            cell.right -=
                parameters.character_spacing * parameters.horizontal_scale * self.to_frame.sx;
        }
        Some(cell)
    }
}

/// The text on one baseline of a column, without spaces around it.
pub(crate) struct PlacedRow {
    /// The indices of its lines, from the start of the row.
    pub(crate) lines: Vec<usize>,
    /// How far across the lines the baseline is.
    pub(crate) baseline: f32,
    /// The font size of most of the text, in points on the page.
    pub(crate) size: f32,
    /// The extent in the frame: rows start on the left and end on the right.
    pub(crate) extent: Rect,
    /// The least space that the start of the row takes on the row before.
    pub(crate) first_word: f32,
    /// The same for the end of the row, which is where text from right to left starts.
    last_word: f32,
    /// The extent in page space.
    pub(crate) bounds: Rect,
    /// How many more characters are read from right to left than from left to right.
    pub(crate) right_to_left: i32,
    /// The list marker it starts with.
    pub(crate) marker: Option<ListMarker>,
    /// Whether it holds nothing but that marker.
    pub(crate) is_only_marker: bool,
}

impl PlacedRow {
    /// Places the line with this `index`; `None` when it shows nothing visible.
    pub(crate) fn of_line(
        content: &PageContent,
        index: usize,
        frame: &ReadingFrame,
    ) -> Option<Self> {
        let line = content.lines.get(index)?;
        let longest = PlacedText::longest(content, line, &frame.from_page)?;
        let size = longest.object.font_size()?;
        let origin = longest.glyphs().next()?.offset;
        let baseline = longest.to_frame.map_point(origin).y;

        let characters = || line.characters.iter();
        let extent = frame.cell_of(content, characters())?;
        let is_finite = [baseline, size, extent.left, extent.right]
            .iter()
            .all(|value| value.is_finite());
        if !is_finite || size <= 0.0 {
            return None;
        }

        let first_word = frame.cell_of(content, LineCharacter::first_word(characters()));
        let last_word = frame.cell_of(content, LineCharacter::first_word(characters().rev()));
        let right_to_left = line.right_to_left();
        let marker = ListMarker::at_start_of(line, index).filter(|_| right_to_left <= 0);
        Some(Self {
            lines: vec![index],
            baseline,
            size,
            extent,
            first_word: first_word.map_or(0.0, |word| word.width()),
            last_word: last_word.map_or(0.0, |word| word.width()),
            bounds: frame.from_page.inverse_map_rect(&extent).ok()?,
            right_to_left,
            is_only_marker: marker.as_ref().is_some_and(|marker| marker.is_all_of(line)),
            marker,
        })
    }

    /// The same row in a frame whose x grows to the other side, for text from right to left.
    pub(crate) fn mirrored(mut self) -> Self {
        self.lines.reverse();
        self.extent = Rect {
            left: -self.extent.right,
            right: -self.extent.left,
            ..self.extent
        };
        std::mem::swap(&mut self.first_word, &mut self.last_word);
        self.marker = None;
        self
    }

    /// Whether `other` is on the same baseline.
    pub(crate) fn is_level_with(&self, other: &Self) -> bool {
        (self.baseline - other.baseline).abs() <= ROW_SHIFT * self.size.max(other.size)
    }

    /// Whether the text of both is about the same size.
    pub(crate) fn is_as_large_as(&self, other: &Self) -> bool {
        self.size.max(other.size) <= LARGEST_RATIO * self.size.min(other.size)
    }

    /// Joins the text of `next`, which is on the same baseline and starts after this row.
    pub(crate) fn join(mut self, next: Self) -> Self {
        if next.extent.width() > self.extent.width() {
            self.baseline = next.baseline;
            self.size = next.size;
        }
        self.lines.extend(next.lines);
        self.extent = self.extent.union(&next.extent);
        self.last_word = next.last_word;
        self.bounds = self.bounds.union(&next.bounds);
        self.right_to_left = self.right_to_left.saturating_add(next.right_to_left);
        self.is_only_marker = false;
        self
    }
}

impl TextLine {
    /// How many more characters are read from right to left than from left to right.
    fn right_to_left(&self) -> i32 {
        let characters = self.characters.iter();
        characters.fold(0, |count, found| match bidi_class(found.character) {
            BidiClass::L => count.saturating_sub(1),
            BidiClass::R | BidiClass::AL => count.saturating_add(1),
            _ => count,
        })
    }
}

impl LineCharacter {
    /// The first word of `characters`. In Chinese and Japanese, which have no spaces, it is two
    /// characters, since punctuation is kept with the one before it.
    fn first_word<'a>(
        characters: impl Iterator<Item = &'a Self>,
    ) -> impl Iterator<Item = &'a Self> {
        let is_space = |found: &&Self| found.character.is_whitespace();
        let mut characters = characters.skip_while(is_space).peekable();
        let script = characters.peek().map(|first| first.character.script());
        let longest = match script {
            Some(Script::Han | Script::Hiragana | Script::Katakana) => 2,
            _ => usize::MAX,
        };
        characters
            .take_while(move |found| !is_space(found))
            .take(longest)
    }
}
