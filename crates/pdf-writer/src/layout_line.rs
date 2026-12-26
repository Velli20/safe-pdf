//! Lines of text.

use std::ops::Range;

use crate::{
    color::ColorSpec,
    content_canvas::ContentCanvas,
    error::WriteResult,
    font::FontSet,
    layout_character::{LayoutCharacter, SOFT_HYPHEN},
    layout_paragraph_text::ParagraphText,
    layout_style::{ParagraphStyle, TextAlignment, TextStyle},
    shaped_text::ShapedText,
};
use pdf_graphics::point::Point;

/// Part of a line in one style.
#[derive(Debug, Clone)]
pub struct LineRun {
    /// The shaped text.
    pub text: ShapedText,
    /// Its color.
    pub color: ColorSpec,
    /// The distance from the left edge of the width available to the line. It is negative for
    /// spaces that end a line of right-to-left text, which reach past the edge.
    pub x: f32,
    /// The position of its text in the paragraph.
    pub(crate) start: usize,
    /// The link it belongs to, as the position of its first run in the paragraph.
    pub(crate) link: Option<usize>,
    /// The part of the line it covers, without spaces at the end.
    pub(crate) extent: RunExtent,
}

/// The part of a line that is covered by a run.
#[derive(Debug, Clone, Copy)]
pub(crate) struct RunExtent {
    /// The distance from the left edge of the width available to the line.
    pub(crate) left: f32,
    /// The width.
    pub(crate) width: f32,
}

/// One line of a paragraph.
#[derive(Debug, Clone)]
pub struct Line {
    /// The runs, in visual order.
    pub runs: Vec<LineRun>,
    /// The width, without spaces at the end.
    pub width: f32,
    /// The height above the baseline.
    pub ascent: f32,
    /// The depth below the baseline, as a negative value.
    pub descent: f32,
    /// The height the line takes up, which is the distance between the baselines of lines
    /// like it.
    pub height: f32,
}

impl Line {
    /// The distance from the top of the line to its baseline.
    #[must_use]
    pub fn baseline(&self) -> f32 {
        let spacing = self.height - (self.ascent - self.descent);
        spacing / 2.0 + self.ascent
    }

    /// Draws the line with its baseline starting at `origin`.
    ///
    /// # Errors
    /// Fails when a font is not one of the document.
    pub(crate) fn draw(&self, origin: Point, canvas: &mut ContentCanvas<'_>) -> WriteResult<()> {
        for run in &self.runs {
            run.draw(origin, canvas)?;
        }
        Ok(())
    }
}

impl LineRun {
    /// Draws the run as part of a line whose baseline starts at `origin`.
    ///
    /// # Errors
    /// Fails when its font is not one of the document.
    pub(crate) fn draw(&self, origin: Point, canvas: &mut ContentCanvas<'_>) -> WriteResult<()> {
        let origin = Point::new(origin.x + self.x, origin.y);
        canvas.draw_text(&self.text, origin, &self.color)
    }
}

/// The part of a paragraph's text that makes up a line.
#[derive(Debug, Clone)]
pub(crate) struct LineSpan {
    /// The bytes drawn, without line breaks and a soft hyphen at the end.
    pub(crate) range: Range<usize>,
    /// Whether the line ends within a word, at a soft hyphen.
    pub(crate) is_hyphenated: bool,
    /// Whether the text or a line break ends the line, instead of a lack of space.
    pub(crate) is_last: bool,
}

/// A shaped run of a line under construction.
struct ShapedRun<'a> {
    /// The text.
    text: ShapedText,
    /// Its style.
    style: &'a TextStyle,
    /// The bytes at the start of the text that are not spaces at the end of the line.
    visible: usize,
    /// The position of the text in the paragraph.
    start: usize,
    /// The link it belongs to.
    link: Option<usize>,
}

impl ShapedRun<'_> {
    /// The part of the line covered when the run starts at `x`.
    fn extent(&self, x: f32) -> RunExtent {
        // Spaces at the end of right-to-left text come first.
        let hanging: f32 = self
            .text
            .glyphs
            .iter()
            .take_while(|glyph| glyph.cluster.start >= self.visible)
            .map(|glyph| glyph.advance)
            .sum();
        RunExtent {
            left: x + hanging,
            width: self.visible_width(),
        }
    }

    /// The width without spaces at the end of the line.
    fn visible_width(&self) -> f32 {
        self.text
            .glyphs
            .iter()
            .filter(|glyph| glyph.cluster.start < self.visible)
            .map(|glyph| glyph.advance)
            .sum()
    }

    /// The advances of the spaces between words.
    fn word_spaces(&mut self) -> impl Iterator<Item = &mut f32> {
        let ShapedText { text, glyphs, .. } = &mut self.text;
        let visible = self.visible;
        glyphs
            .iter_mut()
            .filter(move |glyph| {
                let mut characters = text.get(glyph.cluster.clone()).unwrap_or_default().chars();
                glyph.cluster.start < visible
                    && characters.next().is_some_and(char::separates_words)
                    && characters.next().is_none()
            })
            .map(|glyph| &mut glyph.advance)
    }
}

/// Turns parts of a paragraph into lines.
pub(crate) struct LineBuilder<'a> {
    /// The paragraph.
    pub(crate) text: &'a ParagraphText<'a>,
    /// The arrangement of its lines.
    pub(crate) style: &'a ParagraphStyle,
    /// The fonts.
    pub(crate) fonts: &'a FontSet,
}

impl<'a> LineBuilder<'a> {
    /// Shapes and aligns the line `span`, which is indented by `indent` and otherwise can
    /// fill `width`.
    ///
    /// # Errors
    /// Fails when a font is unknown or cannot be evaluated.
    pub(crate) fn build(&self, span: &LineSpan, indent: f32, width: f32) -> WriteResult<Line> {
        let is_rtl = self.text.is_rtl_at(span.range.start);
        let mut runs = self.shape(span)?;
        if span.is_hyphenated
            && let Some(style) = self.text.style_at(span.range.end)
        {
            let hyphen = ShapedRun {
                text: style.shape_hyphen(self.fonts)?,
                style,
                visible: SOFT_HYPHEN.len_utf8(),
                start: span.range.end,
                link: self.text.link_at(span.range.end),
            };
            let index = if is_rtl { 0 } else { runs.len() };
            runs.insert(index, hyphen);
        }

        let available = width - indent;
        let mut line_width: f32 = runs.iter().map(ShapedRun::visible_width).sum();
        if self.style.alignment == TextAlignment::Justify && !span.is_last {
            line_width += runs.widen_spaces(available - line_width);
        }

        let free = available - line_width;
        let offset = match (self.style.alignment, is_rtl) {
            (TextAlignment::Center, _) => free / 2.0,
            (TextAlignment::Left, _)
            | (TextAlignment::Start | TextAlignment::Justify, false)
            | (TextAlignment::End, true) => 0.0,
            _ => free,
        };
        // Lines are indented on the side they start from.
        let mut x = if is_rtl { offset } else { offset + indent };
        if is_rtl {
            let total: f32 = runs.iter().map(|run| run.text.width()).sum();
            let natural: f32 = runs.iter().map(ShapedRun::visible_width).sum();
            // The spaces at the end of the line are on its left.
            x -= total - natural;
        }

        let mut line = self.empty_line(span)?;
        line.width = line_width;
        for run in runs {
            let advance = run.text.width();
            line.runs.push(LineRun {
                start: run.start,
                link: run.link,
                extent: run.extent(x),
                text: run.text,
                color: run.style.color.clone(),
                x,
            });
            x += advance;
        }
        Ok(line)
    }

    /// Shapes the text of `span`, in visual order.
    fn shape(&self, span: &LineSpan) -> WriteResult<Vec<ShapedRun<'a>>> {
        let visible = self
            .text
            .slice(&span.range)
            .trim_end_matches(char::hangs)
            .len();
        let visible_end = span.range.start.saturating_add(visible);
        self.text
            .pieces(&span.range)
            .into_iter()
            .map(|piece| {
                Ok(ShapedRun {
                    text: self.text.shape(&piece, self.fonts)?,
                    style: piece.style,
                    visible: visible_end.saturating_sub(piece.range.start),
                    start: piece.range.start,
                    link: piece.link,
                })
            })
            .collect()
    }

    /// A line without text that is as high as the fonts of `span` need.
    fn empty_line(&self, span: &LineSpan) -> WriteResult<Line> {
        let mut line = Line {
            runs: Vec::new(),
            width: 0.0,
            ascent: 0.0,
            descent: 0.0,
            height: 0.0,
        };
        let pieces = self.text.pieces(&span.range);
        let mut styles: Vec<_> = pieces.iter().map(|piece| piece.style).collect();
        if styles.is_empty() {
            styles.extend(self.text.style_at(span.range.start));
        }
        for style in styles {
            let program = self.fonts.get(style.font)?.program();
            let extents = program.line_extents(style.size)?;
            line.ascent = line.ascent.max(extents.ascent);
            line.descent = line.descent.min(-extents.descent);
            line.height = line.height.max(style.size * self.style.line_height);
        }
        Ok(line)
    }
}

/// The runs of a line, which are justified together.
trait JustifiedRuns {
    /// Divides `space` between the spaces of the line, and returns how much wider the line is.
    fn widen_spaces(&mut self, space: f32) -> f32;
}

impl JustifiedRuns for Vec<ShapedRun<'_>> {
    fn widen_spaces(&mut self, space: f32) -> f32 {
        if !space.is_finite() || space <= 0.0 {
            return 0.0;
        }
        let mut spaces: Vec<_> = self.iter_mut().flat_map(ShapedRun::word_spaces).collect();
        let count: f32 = spaces.iter().map(|_| 1.0).sum();
        if spaces.is_empty() {
            return 0.0;
        }
        for advance in &mut spaces {
            **advance += space / count;
        }
        space
    }
}

impl TextStyle {
    /// The hyphen shown for a soft hyphen at the end of a line, which stands for that
    /// character.
    ///
    /// # Errors
    /// Fails when the font is not one of `fonts`.
    pub(crate) fn shape_hyphen(&self, fonts: &FontSet) -> WriteResult<ShapedText> {
        let mut hyphen = fonts.shape(self.font, self.size, "-")?;
        hyphen.text = SOFT_HYPHEN.to_string();
        for glyph in &mut hyphen.glyphs {
            glyph.cluster = 0..hyphen.text.len();
        }
        Ok(hyphen)
    }
}
