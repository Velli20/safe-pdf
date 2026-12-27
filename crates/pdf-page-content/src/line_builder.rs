//! Division of text into lines.

use pdf_graphics::{point::Point, rect::Rect, transform::Transform};

use crate::{
    page_object::{PageObject, PageObjectId, PageObjectKind},
    text_line::{GlyphPosition, LineCharacter, TextLine},
    text_object::{TextGlyph, TextObject},
};

/// The narrowest gap that separates words, in fractions of the font size.
const WORD_GAP: f32 = 0.18;
/// The widest gap within a line. Wider ones separate columns.
const WIDEST_GAP: f32 = 2.0;
/// How far text can start before the end of the text it continues, as kerning does.
const DEEPEST_OVERLAP: f32 = 0.5;
/// How far the baseline can move within a line, as for superscripts.
const BASELINE_SHIFT: f32 = 0.5;
/// How much the directions of two texts on one line can differ, as the sine of the angle.
const LARGEST_TURN: f32 = 0.02;

/// Collects the text objects of a page into lines.
#[derive(Default)]
pub(crate) struct LineBuilder {
    /// The finished lines.
    lines: Vec<TextLine>,
    /// The line being collected.
    line: TextLine,
    /// Where it ends so far.
    end: Option<LineEnd>,
}

/// The end of the text collected so far.
struct LineEnd {
    /// Maps text space, with its origin at the end of the text, to page space.
    frame: Transform,
    /// The font size in that text space, which is never zero.
    size: f32,
}

impl LineEnd {
    /// The distance from the end of the line to text that starts at `start`, in fractions of
    /// the font size; `None` when that text runs in another direction.
    fn gap_to(&self, start: &Transform) -> Option<Point> {
        let mut relative = *start;
        relative.concat(&self.frame.try_inverse().ok()?);
        let length = relative.sx.hypot(relative.ky);
        let continues = relative.sx > 0.0 && relative.ky.abs() <= LARGEST_TURN * length;
        continues.then(|| Point::new(relative.tx / self.size, relative.ty / self.size))
    }
}

impl LineBuilder {
    /// The lines that the text among `objects` forms.
    pub(crate) fn build(objects: &[PageObject]) -> Vec<TextLine> {
        let mut builder = Self::default();
        for object in objects {
            if let PageObjectKind::Text(text) = &object.kind
                && !text.glyphs.is_empty()
            {
                builder.add(object, text);
            }
        }
        builder.finish_line();
        builder.lines
    }

    /// Adds the text of `object`.
    fn add(&mut self, object: &PageObject, text: &TextObject) {
        let mut start = text.start.matrix;
        start.concat(&object.transform);
        if !self.continues_at(&start, text) {
            self.finish_line();
        }

        self.line.objects.push(object.id);
        if let Some(bounds) = object.bounds {
            let union = |line: Rect| line.union(&bounds);
            self.line.bounds = Some(self.line.bounds.map_or(bounds, union));
        }
        self.add_glyphs(object.id, text);

        let mut frame = text.end.matrix;
        frame.concat(&object.transform);
        let size = text.style.font_size.abs();
        self.end = (text.is_horizontal() && size > 0.0).then_some(LineEnd { frame, size });
    }

    /// Whether `text`, which starts at `start`, is on the current line. Adds the space
    /// between them if so.
    fn continues_at(&mut self, start: &Transform, text: &TextObject) -> bool {
        let Some(gap) = self.end.as_ref().and_then(|end| end.gap_to(start)) else {
            return false;
        };
        let is_near = (-DEEPEST_OVERLAP..=WIDEST_GAP).contains(&gap.x);
        if !text.is_horizontal() || !is_near || gap.y.abs() > BASELINE_SHIFT {
            return false;
        }
        self.add_gap(gap.x);
        true
    }

    /// Adds the characters of the glyphs of `text`, with the spaces between them.
    fn add_glyphs(&mut self, object: PageObjectId, text: &TextObject) {
        let size = text.style.font_size.abs();
        let mut previous: Option<&TextGlyph> = None;
        for (index, glyph) in text.glyphs.iter().enumerate() {
            if let Some(previous) = previous
                && text.is_horizontal()
            {
                self.add_gap((glyph.offset.x - previous.end().x) / size);
            }
            previous = Some(glyph);

            let glyph_position = Some(GlyphPosition {
                object,
                glyph: index,
            });
            let characters = match glyph.unicode.as_slice() {
                [] => &[char::REPLACEMENT_CHARACTER],
                characters => characters,
            };
            let characters = characters.iter().map(|character| LineCharacter {
                character: *character,
                glyph: glyph_position,
            });
            self.line.characters.extend(characters);
        }
    }

    /// Adds a space for a gap of `width`, in fractions of the font size, if it separates words.
    fn add_gap(&mut self, width: f32) {
        let follows_text = self
            .line
            .characters
            .last()
            .is_some_and(|last| !last.character.is_whitespace());
        if width > WORD_GAP && follows_text {
            self.line.characters.push(LineCharacter {
                character: ' ',
                glyph: None,
            });
        }
    }

    /// Ends the current line.
    fn finish_line(&mut self) {
        let line = std::mem::take(&mut self.line);
        if !line.objects.is_empty() {
            self.lines.push(line);
        }
        self.end = None;
    }
}
