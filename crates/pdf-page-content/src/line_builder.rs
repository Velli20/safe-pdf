//! Division of text into lines.

use pdf_graphics::{LineFrame, rect::Rect, transform::Transform};

use crate::{
    page_object::{PageObject, PageObjectId, PageObjectKind},
    text_line::{GlyphPosition, LineCharacter, TextLine},
    text_object::{TextGlyph, TextObject},
};

/// The narrowest gap that separates words, in fractions of the font size.
pub(crate) const WORD_GAP: f32 = 0.18;
/// The widest gap within a line. Wider ones separate columns.
const WIDEST_GAP: f32 = 2.0;
/// How far text can start before the end of the text it continues, as kerning does.
const DEEPEST_OVERLAP: f32 = 0.5;
/// How far the baseline can move within a line, as for superscripts.
const BASELINE_SHIFT: f32 = 0.5;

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
    /// Whether the text runs from left to right in it, instead of from top to bottom.
    is_horizontal: bool,
}

/// The way from the end of a line to other text, in fractions of the font size.
struct LineGap {
    /// The distance along the line.
    along: f32,
    /// The distance across the line.
    across: f32,
}

impl LineEnd {
    /// The gap between the end of the line and text that starts at `start`; `None` when that text
    /// runs in another direction.
    fn gap_to(&self, start: &Transform) -> Option<LineGap> {
        let relative = self.frame.try_inverse().ok()?.post_concatenated(start);
        let length = relative.sx.hypot(relative.ky);
        let continues = relative.sx > 0.0 && relative.ky.abs() <= LineFrame::LARGEST_TURN * length;
        if !continues {
            return None;
        }
        let (along, across) = if self.is_horizontal {
            (relative.tx, relative.ty)
        } else {
            (-relative.ty, relative.tx)
        };
        Some(LineGap {
            along: along / self.size,
            across: across / self.size,
        })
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
        let start = object.transform.post_concatenated(&text.start.matrix);
        if !self.continues_at(&start, text) {
            self.finish_line();
        }

        self.line.objects.push(object.id);
        if let Some(bounds) = object.bounds {
            let union = |line: Rect| line.union(&bounds);
            self.line.bounds = Some(self.line.bounds.map_or(bounds, union));
        }
        self.add_glyphs(object.id, text);

        let frame = object.transform.post_concatenated(&text.end.matrix);
        let size = text.parameters.font_size.abs();
        self.end = (size > 0.0).then_some(LineEnd {
            frame,
            size,
            is_horizontal: text.is_horizontal(),
        });
    }

    /// Whether `text`, which starts at `start`, is on the current line. Adds the space
    /// between them if so.
    fn continues_at(&mut self, start: &Transform, text: &TextObject) -> bool {
        let end = self.end.as_ref();
        let end = end.filter(|end| end.is_horizontal == text.is_horizontal());
        let Some(gap) = end.and_then(|end| end.gap_to(start)) else {
            return false;
        };
        let is_near = (-DEEPEST_OVERLAP..=WIDEST_GAP).contains(&gap.along);
        if !is_near || gap.across.abs() > BASELINE_SHIFT {
            return false;
        }
        self.add_gap(gap.along);
        true
    }

    /// Adds the characters of the glyphs of `text`, with the spaces between them.
    fn add_glyphs(&mut self, object: PageObjectId, text: &TextObject) {
        let size = text.parameters.font_size.abs();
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
