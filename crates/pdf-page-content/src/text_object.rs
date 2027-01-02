//! Text shown by one operator.

use std::{ops::Range, sync::Arc};

use pdf_cmap::{UnicodeSequence, WritingMode};
use pdf_font::{FontFaceId, pdf_font_handle::PdfFontHandle};
use pdf_graphics::{TextRenderingMode, point::Point, rect::Rect};
use pdf_text_engine::{text_parameters::TextParameters, text_position::TextPosition};

/// Text shown by one operator, with the text state it is shown in.
#[derive(Clone)]
pub struct TextObject {
    /// Where the text starts, after the operator moved to the next line if it does so.
    pub start: TextPosition,
    /// Where text after it continues.
    pub end: TextPosition,
    /// The size and spacing.
    pub parameters: TextParameters,
    /// How the glyphs are painted.
    pub rendering_mode: TextRenderingMode,
    /// The font, or `None` when none was selected or it cannot be used. The text is then not
    /// drawn and has no glyphs.
    pub font: Option<TextFont>,
    /// The glyphs in drawing order.
    pub glyphs: Vec<TextGlyph>,
    /// The operator that begins the innermost marked content around the text whose inline
    /// properties state another text for it (`/ActualText`).
    pub actual_text: Option<usize>,
}

impl TextObject {
    /// The text, without spaces for gaps.
    #[must_use]
    pub fn text(&self) -> String {
        self.glyphs
            .iter()
            .flat_map(|glyph| glyph.unicode.as_slice())
            .collect()
    }

    /// The characters that no available font can draw. Invisible text has none.
    pub(crate) fn missing_characters(&self) -> impl Iterator<Item = char> + '_ {
        let is_painted = self.rendering_mode.paint_mode().is_some();
        self.glyphs
            .iter()
            .filter(move |glyph| is_painted && glyph.is_missing)
            .flat_map(|glyph| glyph.unicode.as_slice().iter().copied())
    }

    /// The glyphs that are painted in some font. Invisible text has none.
    pub(crate) fn painted_glyphs(&self) -> impl Iterator<Item = &TextGlyph> {
        let is_painted = self.rendering_mode.paint_mode().is_some();
        let glyphs = self.glyphs.iter();
        glyphs.filter(move |glyph| is_painted && !glyph.is_missing)
    }

    /// The direction the text runs in, in its own coordinate system.
    #[must_use]
    pub fn writing_mode(&self) -> WritingMode {
        self.font.as_ref().map_or(WritingMode::Horizontal, |font| {
            font.handle.spec().writing_mode()
        })
    }

    /// Whether the text runs from left to right in its own coordinate system, instead of from
    /// top to bottom.
    #[must_use]
    pub fn is_horizontal(&self) -> bool {
        self.writing_mode() == WritingMode::Horizontal
    }
}

/// The font of a text object.
#[derive(Clone)]
pub struct TextFont {
    /// The loaded font.
    pub handle: Arc<PdfFontHandle>,
    /// The operator that selected it.
    pub operator: usize,
}

/// A glyph of a text object.
#[derive(Debug, Clone)]
pub struct TextGlyph {
    /// The text it stands for.
    pub unicode: UnicodeSequence,
    /// Whether no available font can draw it.
    pub is_missing: bool,
    /// The face it is drawn from when the font, or what substitutes all of it, lacks it.
    pub fallback: Option<FontFaceId>,
    /// The index of the string that holds its code among the strings and adjustments the
    /// operator shows.
    pub item: usize,
    /// The bytes of its code in that string.
    pub bytes: Range<usize>,
    /// Its distance from the start of the text, in text space.
    pub offset: Point,
    /// The distance to the end of the glyph, in text space.
    pub advance: Point,
    /// Its cell in text space, with the origin where the text starts.
    pub cell: Rect,
    /// The rectangle around its cell in page space.
    pub bounds: Rect,
}

impl TextGlyph {
    /// Whether it stands for anything but spaces.
    #[must_use]
    pub fn is_visible(&self) -> bool {
        let characters = self.unicode.as_slice();
        characters.is_empty() || !characters.iter().all(|found| found.is_whitespace())
    }

    /// Where the glyph ends, relative to the start of the text.
    #[must_use]
    pub fn end(&self) -> Point {
        Point::new(
            self.offset.x + self.advance.x,
            self.offset.y + self.advance.y,
        )
    }
}
