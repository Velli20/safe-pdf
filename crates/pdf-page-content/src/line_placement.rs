//! Where lines of text are, seen in the direction the text runs in.

use pdf_graphics::{Bounds, LineFrame, rect::Rect, transform::Transform};
use unicode_bidi::{BidiClass, bidi_class};
use unicode_script::{Script, UnicodeScript};

use crate::{
    list_marker::ListMarker,
    page_content::PageContent,
    page_object::PageObject,
    text_line::{LineCharacter, TextLine},
    text_object::{TextGlyph, TextObject},
};

/// How far apart the baselines of text on one row can be, in fractions of the font size.
const ROW_SHIFT: f32 = 0.3;
/// How much larger text of the same paragraph can be.
const LARGEST_RATIO: f32 = 1.08;

impl PageObject {
    /// The frame of its text, in which x grows along the line and y towards the next one.
    pub(crate) fn text_frame(&self) -> Option<LineFrame> {
        let text = self.text()?;
        let cell = text
            .parameters
            .reading_quad(&Rect::UNIT_RECT, text.writing_mode());
        // Positions far from the origin would round the difference of the corners.
        LineFrame::of(&cell.transformed(&self.text_to_page()?.linear()))
    }
}

impl TextObject {
    /// The glyphs that are not spaces.
    fn visible_glyphs(&self) -> impl Iterator<Item = &TextGlyph> {
        self.glyphs.iter().filter(|glyph| {
            let characters = glyph.unicode.as_slice();
            characters.is_empty() || !characters.iter().all(|found| found.is_whitespace())
        })
    }

    /// The cell of the glyph with this `index` in the frame that `to_frame` maps to, without the
    /// character spacing that is added after it.
    fn cell_in(&self, to_frame: &Transform, index: usize) -> Option<Rect> {
        let mut cell = to_frame.map_rect(&self.glyphs.get(index)?.cell);
        if self.is_horizontal() {
            let parameters = &self.parameters;
            cell.right -= parameters.character_spacing * parameters.horizontal_scale * to_frame.sx;
        }
        Some(cell)
    }
}

/// A character of a line and where it is.
struct PlacedCharacter {
    /// The character.
    character: char,
    /// The cell of its glyph in the frame; `None` for spaces.
    cell: Option<Rect>,
}

impl PlacedCharacter {
    /// Places `found`, a character of a line of `content`.
    fn new(content: &PageContent, found: &LineCharacter, frame: &LineFrame) -> Self {
        let visible = found.glyph.filter(|_| !found.character.is_whitespace());
        let cell = visible.and_then(|position| {
            let object = content.object(position.object)?;
            let to_frame = frame.transform().post_concatenated(&object.text_to_page()?);
            object.text()?.cell_in(&to_frame, position.glyph)
        });
        Self {
            character: found.character,
            cell,
        }
    }

    /// The extent of `characters`; `None` when they are all spaces.
    fn extent<'a>(characters: impl Iterator<Item = &'a Self>) -> Option<Rect> {
        let cells = characters.filter_map(|found| found.cell);
        cells.reduce(|all, cell| all.union(&cell))
    }

    /// The width of the first word of `characters`. In Chinese and Japanese, which have no spaces,
    /// it is two characters, since punctuation is kept with the one before it.
    fn first_word<'a>(characters: impl Iterator<Item = &'a Self>) -> f32 {
        let is_space = |found: &&Self| found.character.is_whitespace();
        let mut characters = characters.skip_while(is_space).peekable();
        let longest = match characters.peek().map(|first| first.character.script()) {
            Some(Script::Han | Script::Hiragana | Script::Katakana) => 2,
            _ => usize::MAX,
        };
        let word = characters.take_while(|found| !is_space(found));
        Self::extent(word.take(longest)).map_or(0.0, |word| word.width())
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
    /// Places the line of `content` with this `index`, whose longest text is `longest`; `None` when
    /// it has no usable position.
    pub(crate) fn of_line(
        content: &PageContent,
        index: usize,
        longest: &PageObject,
        frame: &LineFrame,
    ) -> Option<Self> {
        let line = content.lines.get(index)?;
        let size = longest.font_size()?;
        let origin = longest.text()?.visible_glyphs().next()?.offset;
        let to_page = longest.text_to_page()?;
        let baseline = frame.transform().map_point(to_page.map_point(origin)).y;
        if !baseline.is_finite() || !size.is_finite() || size <= 0.0 {
            return None;
        }

        let characters = line.characters.iter();
        let characters: Vec<_> = characters
            .map(|found| PlacedCharacter::new(content, found, frame))
            .collect();
        let extent = PlacedCharacter::extent(characters.iter())?;
        let right_to_left = line.right_to_left();
        let marker = ListMarker::at_start_of(line, index).filter(|_| right_to_left <= 0);
        Some(Self {
            lines: vec![index],
            baseline,
            size,
            extent,
            first_word: PlacedCharacter::first_word(characters.iter()),
            last_word: PlacedCharacter::first_word(characters.iter().rev()),
            bounds: frame.quad(extent).bounds()?,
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
        // Text that is drawn twice can end before the text it covers.
        if next.extent.right >= self.extent.right {
            self.last_word = next.last_word;
        }
        if next.extent.width() > self.extent.width() {
            self.baseline = next.baseline;
            self.size = next.size;
        }
        self.lines.extend(next.lines);
        self.extent = self.extent.union(&next.extent);
        self.bounds = self.bounds.union(&next.bounds);
        self.right_to_left = self.right_to_left.saturating_add(next.right_to_left);
        self.is_only_marker &= next.is_only_marker;
        self
    }
}

impl Bounds for PlacedRow {
    fn bounds(&self) -> Option<Rect> {
        Some(self.bounds)
    }
}

impl TextLine {
    /// The object among those of `content` that shows the most of the line, which is not a
    /// superscript or initial; `None` when nothing is visible.
    pub(crate) fn longest_text<'a>(&self, content: &'a PageContent) -> Option<&'a PageObject> {
        let length = |object: &&PageObject| {
            let text = object.text();
            text.map_or(0, |text| text.visible_glyphs().count())
        };
        let objects = self.objects.iter().filter_map(|id| content.object(*id));
        objects
            .max_by_key(length)
            .filter(|object| length(object) > 0)
    }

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
