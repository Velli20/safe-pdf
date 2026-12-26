//! The text of a paragraph, divided into parts that can be shaped.

use std::ops::Range;

use rustybuzz::Direction;
use unicode_bidi::BidiInfo;
use unicode_script::{Script, UnicodeScript};

use crate::{
    error::WriteResult, font::FontSet, layout_paragraph::TextRun, layout_style::TextStyle,
    shaped_text::ShapedText,
};

/// Consecutive text in one style and script.
struct TextSegment<'a> {
    /// The bytes of the paragraph's text.
    range: Range<usize>,
    /// The style.
    style: &'a TextStyle,
    /// The script, or `Common` when nothing before it decides one.
    script: Script,
    /// The position of the first run of the link it belongs to.
    link: Option<usize>,
}

/// Text in one style, script and direction.
pub(crate) struct TextPiece<'a> {
    /// The bytes of the paragraph's text.
    pub(crate) range: Range<usize>,
    /// The style.
    pub(crate) style: &'a TextStyle,
    /// The direction.
    direction: Direction,
    /// The position of the first run of the link it belongs to.
    pub(crate) link: Option<usize>,
}

/// The text of a paragraph with its styles, scripts and directions.
pub(crate) struct ParagraphText<'a> {
    /// The text.
    pub(crate) text: &'a str,
    /// The directions.
    bidi: BidiInfo<'a>,
    /// Whether any text runs from right to left.
    has_rtl: bool,
    /// The segments, in logical order.
    segments: Vec<TextSegment<'a>>,
}

impl<'a> ParagraphText<'a> {
    /// Analyzes `text`, the joined text of `runs`.
    pub(crate) fn new(text: &'a str, runs: &'a [TextRun]) -> Self {
        let bidi = BidiInfo::new(text, None);
        let mut paragraph = Self {
            text,
            has_rtl: bidi.has_rtl(),
            bidi,
            segments: Vec::new(),
        };
        let mut start = 0_usize;
        let mut first = 0_usize;
        let mut previous = None;
        for (index, run) in runs.iter().enumerate() {
            if run.link.as_ref() != previous {
                first = index;
                previous = run.link.as_ref();
            }
            let end = start.saturating_add(run.text.len());
            paragraph.add_segments(TextSegment {
                range: start..end,
                style: &run.style,
                script: Script::Common,
                link: run.link.as_ref().map(|_| first),
            });
            start = end;
        }
        paragraph
    }

    /// Divides `run` by script.
    fn add_segments(&mut self, run: TextSegment<'a>) {
        let mut segment = TextSegment {
            range: run.range.start..run.range.start,
            ..run
        };
        for character in self.slice(&run.range).chars() {
            let script = character.segment_script();
            if segment.script == Script::Common {
                segment.script = script;
            } else if script != Script::Common && script != segment.script {
                let end = segment.range.end;
                self.segments.push(segment);
                segment = TextSegment {
                    range: end..end,
                    script,
                    ..run
                };
            }
            segment.range.end = segment.range.end.saturating_add(character.len_utf8());
        }
        // Kept when empty, for the style of a paragraph without text.
        self.segments.push(segment);
    }

    /// The text in `range`.
    pub(crate) fn slice(&self, range: &Range<usize>) -> &'a str {
        self.text.get(range.clone()).unwrap_or_default()
    }

    /// The segment of the character at `position`, or the last one before it.
    fn segment_at(&self, position: usize) -> Option<&TextSegment<'a>> {
        self.segments
            .iter()
            .find(|segment| segment.range.contains(&position))
            .or_else(|| self.segments.last())
    }

    /// The style of the character at `position`, or the last one before it.
    pub(crate) fn style_at(&self, position: usize) -> Option<&'a TextStyle> {
        self.segment_at(position).map(|segment| segment.style)
    }

    /// The link of the character at `position`, or the last one before it, as the position of
    /// its first run.
    pub(crate) fn link_at(&self, position: usize) -> Option<usize> {
        self.segment_at(position).and_then(|segment| segment.link)
    }

    /// Whether the text around `position` as a whole runs from right to left.
    pub(crate) fn is_rtl_at(&self, position: usize) -> bool {
        if !self.has_rtl {
            return false;
        }
        self.bidi
            .paragraphs
            .iter()
            .find(|paragraph| paragraph.range.contains(&position))
            .or_else(|| self.bidi.paragraphs.last())
            .is_some_and(|paragraph| paragraph.level.is_rtl())
    }

    /// The pieces of the whole text. Only those between two line breaks are in visual order.
    pub(crate) fn all_pieces(&self) -> Vec<TextPiece<'a>> {
        self.bidi
            .paragraphs
            .iter()
            .flat_map(|paragraph| self.pieces(&paragraph.range))
            .collect()
    }

    /// The pieces of the line `line`, which contains no line break, in visual order.
    pub(crate) fn pieces(&self, line: &Range<usize>) -> Vec<TextPiece<'a>> {
        if line.is_empty() {
            return Vec::new();
        }
        if !self.has_rtl {
            return self.directed_pieces(line, Direction::LeftToRight);
        }
        let paragraph = self
            .bidi
            .paragraphs
            .iter()
            .find(|paragraph| paragraph.range.contains(&line.start));
        let Some(paragraph) = paragraph else {
            return Vec::new();
        };
        let (levels, runs) = self.bidi.visual_runs(paragraph, line.clone());
        runs.iter()
            .flat_map(|run| {
                let is_rtl = levels.get(run.start).is_some_and(|level| level.is_rtl());
                let direction = if is_rtl {
                    Direction::RightToLeft
                } else {
                    Direction::LeftToRight
                };
                self.directed_pieces(run, direction)
            })
            .collect()
    }

    /// The pieces of `range`, all of which runs in `direction`, in visual order.
    fn directed_pieces(&self, range: &Range<usize>, direction: Direction) -> Vec<TextPiece<'a>> {
        let mut pieces: Vec<_> = self
            .segments
            .iter()
            .map(|segment| TextPiece {
                range: segment.range.start.max(range.start)..segment.range.end.min(range.end),
                style: segment.style,
                direction,
                link: segment.link,
            })
            .filter(|piece| !piece.range.is_empty())
            .collect();
        if direction == Direction::RightToLeft {
            pieces.reverse();
        }
        pieces
    }

    /// Shapes `piece`.
    ///
    /// # Errors
    /// Fails when its font is not one of `fonts`.
    pub(crate) fn shape(&self, piece: &TextPiece<'_>, fonts: &FontSet) -> WriteResult<ShapedText> {
        let TextPiece {
            range,
            style,
            direction,
            ..
        } = piece;
        fonts.shape_run(style.font, style.size, self.slice(range), Some(*direction))
    }
}

/// The script a character is shaped with.
trait SegmentScript {
    /// The script, or `Common` for a character that takes that of the text around it.
    fn segment_script(self) -> Script;
}

impl SegmentScript for char {
    fn segment_script(self) -> Script {
        match self.script() {
            Script::Inherited | Script::Unknown => Script::Common,
            // Japanese mixes these, and none has shaping rules of its own.
            Script::Hiragana | Script::Katakana | Script::Bopomofo => Script::Han,
            script => script,
        }
    }
}
