//! Changes to the text of a paragraph.

use std::ops::Range;

use pdf_font_embedding::EmbeddedFont;
use pdf_graphics::TextAlignment;
use pdf_object_writer::ObjectRef;
use pdf_page_content::{
    PageContent, PageObjectId, PageObjectKind, ParagraphCharacter, ParagraphRow, ParagraphText,
    PlacedGlyph, TextColumn,
};
use unicode_bidi::BidiInfo;

use crate::{
    common_ends::CommonEnds,
    error::{WriteError, WriteResult},
};

/// The distance between the baselines of a paragraph with a single row, as a multiple of the font
/// size.
const USUAL_SPACING: f32 = 1.2;
/// How much wider than a single row its column has to be to tell where rows end, in fractions of
/// the font size.
const LEAST_WIDER: f32 = 0.1;
/// How far a glyph can start before the one it follows, in fractions of the font size. Text that
/// is drawn twice starts again.
const DEEPEST_RETURN: f32 = 0.05;

/// New text for part of a paragraph.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParagraphReplacement {
    /// The characters it replaces, among those of the [`ParagraphText`]. An empty range inserts.
    pub characters: Range<usize>,
    /// The new text. Line breaks in it become spaces.
    pub text: String,
}

/// Text that is replaced in a paragraph.
#[derive(Debug, Clone)]
pub(crate) struct ParagraphChange {
    /// The characters it replaces, which show whole glyphs.
    pub(crate) characters: Range<usize>,
    /// The new text.
    pub(crate) text: String,
    /// The glyph that the new text looks like.
    pub(crate) model: PlacedGlyph,
}

/// A paragraph whose text changes, and the area that its rows fill.
#[derive(Debug, Clone)]
pub(crate) struct ParagraphEdit {
    /// The text before the changes.
    pub(crate) text: ParagraphText,
    /// The changes, in order.
    pub(crate) changes: Vec<ParagraphChange>,
    /// Draws what the fonts of the text cannot.
    pub(crate) fallback: Option<ObjectRef<EmbeddedFont>>,
    /// How the rows fill the width.
    pub(crate) alignment: TextAlignment,
    /// Where rows start.
    pub(crate) left: f32,
    /// Where rows end; infinite when nothing tells.
    pub(crate) right: f32,
    /// The distance between the baselines of rows that are added.
    pub(crate) line_spacing: f32,
}

impl ParagraphEdit {
    /// Prepares to make `replacements` in the paragraph of `column` with this `index`; `None` when
    /// they change nothing.
    ///
    /// # Errors
    /// Fails when there is no such text, it cannot be laid out again, or replacements overlap.
    pub(crate) fn new(
        content: &PageContent,
        column: &TextColumn,
        index: usize,
        replacements: &[ParagraphReplacement],
        fallback: Option<ObjectRef<EmbeddedFont>>,
    ) -> WriteResult<Option<Self>> {
        let paragraph = column.paragraphs.get(index);
        let paragraph = paragraph.ok_or(WriteError::UnknownText)?;
        let text = content
            .paragraph_text(paragraph)
            .ok_or(WriteError::UnknownText)?;
        text.check_editable(content)?;

        let mut changes = Vec::new();
        for replacement in replacements {
            changes.extend(text.change(replacement)?);
        }
        if changes.is_empty() {
            return Ok(None);
        }
        changes.sort_by_key(|change| change.characters.start);
        let overlaps = changes.array_windows().any(|[change, next]| {
            next.characters.start < change.characters.end
                || next.characters.start == change.characters.start
        });
        if overlaps {
            return Err(WriteError::OverlappingTextEdits);
        }

        let last = text.rows.last().ok_or(WriteError::UnknownText)?;
        let alignment = paragraph.alignment.unwrap_or(TextAlignment::Start);
        let mut edit = Self {
            line_spacing: paragraph.line_spacing.unwrap_or(USUAL_SPACING * last.size),
            alignment,
            left: 0.0,
            right: f32::INFINITY,
            changes,
            fallback,
            text,
        };
        edit.measure(column).ok_or(WriteError::UnknownText)?;
        Ok(Some(edit))
    }

    /// Finds where rows start and end.
    fn measure(&mut self, column: &TextColumn) -> Option<()> {
        let extents: Vec<_> = (0..self.text.rows.len())
            .filter_map(|row| self.text.row_extent(row))
            .collect();
        let (first, others) = extents.split_first()?;
        let Some((last, before_last)) = extents.split_last().filter(|_| !others.is_empty()) else {
            self.left = first.start;
            let column = self.text.frame.transform().map_rect(&column.bounds);
            let size = self.text.rows.first()?.size;
            if column.right > first.end + LEAST_WIDER * size {
                self.right = column.right;
            }
            return Some(());
        };
        let farthest = |extents: &[RowExtent]| {
            let ends = extents.iter().map(|extent| extent.end);
            ends.fold(f32::NEG_INFINITY, f32::max)
        };
        let nearest = |extents: &[RowExtent]| {
            let starts = extents.iter().map(|extent| extent.start);
            starts.fold(f32::INFINITY, f32::min)
        };
        self.right = match self.alignment {
            // The last row is not widened, but can still be the widest by rounding.
            TextAlignment::Justify => farthest(before_last).max(last.end),
            _ => farthest(&extents),
        };
        self.left = match self.alignment {
            TextAlignment::Center | TextAlignment::End | TextAlignment::Right => nearest(&extents),
            _ => nearest(others),
        };
        Some(())
    }

    /// Whether it changes the object `id`.
    pub(crate) fn contains(&self, id: PageObjectId) -> bool {
        self.objects().any(|object| object == id)
    }

    /// The objects that show the paragraph, some more than once.
    pub(crate) fn objects(&self) -> impl Iterator<Item = PageObjectId> {
        self.text.objects()
    }
}

/// Where the visible text of a row starts and ends.
#[derive(Debug, Clone, Copy)]
pub(crate) struct RowExtent {
    /// The start.
    pub(crate) start: f32,
    /// The end.
    pub(crate) end: f32,
}

/// Reading and checking of the text of a paragraph that is to change.
pub(crate) trait EditableParagraph {
    /// The objects that show it, some more than once.
    fn objects(&self) -> impl Iterator<Item = PageObjectId>;

    /// The characters of the row with this `index` that are laid out again, which are not part of
    /// a list marker.
    fn flowing(&self, index: usize) -> Option<Range<usize>>;

    /// Where those characters are; `None` when there are none.
    fn row_extent(&self, index: usize) -> Option<RowExtent>;

    /// Fails when the text cannot be laid out again.
    fn check_editable(&self, content: &PageContent) -> WriteResult<()>;

    /// The change that `replacement` makes; `None` when it makes none.
    fn change(&self, replacement: &ParagraphReplacement) -> WriteResult<Option<ParagraphChange>>;
}

impl EditableParagraph for ParagraphText {
    fn objects(&self) -> impl Iterator<Item = PageObjectId> {
        let glyphs = self.characters.iter().filter_map(|found| found.glyph);
        glyphs.map(|glyph| glyph.position.object)
    }

    fn flowing(&self, index: usize) -> Option<Range<usize>> {
        let ParagraphRow { characters, .. } = self.rows.get(index)?;
        Some(characters.start.max(self.text_start)..characters.end)
    }

    fn row_extent(&self, index: usize) -> Option<RowExtent> {
        let characters = self.characters.get(self.flowing(index)?)?;
        let visible = |found: &ParagraphCharacter| {
            let is_visible = !found.character.is_whitespace();
            found.glyph.filter(|_| is_visible)
        };
        Some(RowExtent {
            start: characters.iter().find_map(visible)?.start.x,
            end: characters.iter().rev().find_map(visible)?.end.x,
        })
    }

    fn check_editable(&self, content: &PageContent) -> WriteResult<()> {
        let is_vertical = self.objects().any(|id| {
            let object = content.object(id);
            object.is_some_and(|object| match &object.kind {
                PageObjectKind::Text(text) => !text.is_horizontal(),
                _ => false,
            })
        });
        if is_vertical {
            return Err(WriteError::UneditableObject("its text runs top to bottom"));
        }
        if BidiInfo::new(&self.text(), None).has_rtl() {
            return Err(WriteError::UneditableObject("its text runs right to left"));
        }
        for row in &self.rows {
            let characters = self.characters.get(row.characters.clone());
            let characters = characters.unwrap_or_default().iter();
            let visible: Vec<_> = characters
                .filter(|found| found.glyph.is_some() && !found.character.is_whitespace())
                .collect();
            let is_repeated = visible
                .array_windows()
                .any(|[found, next]| found.is_repeated_by(next, DEEPEST_RETURN * row.size));
            if is_repeated {
                return Err(WriteError::UneditableObject("its text is drawn twice"));
            }
        }
        Ok(())
    }

    fn change(&self, replacement: &ParagraphReplacement) -> WriteResult<Option<ParagraphChange>> {
        let characters = &replacement.characters;
        let old = self.characters.get(characters.clone());
        let old = old.ok_or(WriteError::UnknownText)?;
        let old: Vec<char> = old.iter().map(|found| found.character).collect();
        let text = replacement.text.replace(char::is_whitespace, " ");
        let common = CommonEnds::new(&old, &text);
        let mut text = common.trim_text(&text);
        let Range { mut start, mut end } = common.trim(characters);
        if start == end && text.is_empty() {
            return Ok(None);
        }
        if BidiInfo::new(&text, None).has_rtl() {
            return Err(WriteError::UneditableObject("its text runs right to left"));
        }

        // A glyph that shows several characters can only be replaced as a whole.
        while let Some(shared) = self.shared_characters(start) {
            text.insert(0, shared.before);
            start = start.saturating_sub(1);
        }
        while let Some(shared) = self.shared_characters(end) {
            text.push(shared.after);
            end = end.saturating_add(1);
        }
        if start < self.text_start {
            return Err(WriteError::UneditableObject("it is a list marker"));
        }

        let glyph = |found: &ParagraphCharacter| found.glyph;
        let removed = self.characters.get(start..end).unwrap_or_default();
        let before = self.characters.get(..start).unwrap_or_default();
        let after = self.characters.get(end..).unwrap_or_default();
        let next = after.iter().find_map(glyph);
        // Text at the start of a row belongs to that row, not to the one before.
        let mut rows = self.rows.iter();
        let starts_row = start == self.text_start
            || rows.any(|row| !row.characters.is_empty() && row.characters.start == start);
        let model = removed
            .iter()
            .find_map(glyph)
            .or_else(|| next.filter(|_| starts_row))
            .or_else(|| before.iter().rev().find_map(glyph))
            .or(next);
        Ok(Some(ParagraphChange {
            characters: start..end,
            text,
            model: model.ok_or(WriteError::UnknownText)?,
        }))
    }
}

/// Two neighboring characters that one glyph shows, as in a ligature.
struct SharedCharacters {
    /// The first one.
    before: char,
    /// The second one.
    after: char,
}

/// Finding of characters that belong together.
trait SharedGlyphs {
    /// The characters around `index`, if the same glyph shows both.
    fn shared_characters(&self, index: usize) -> Option<SharedCharacters>;
}

impl SharedGlyphs for ParagraphText {
    fn shared_characters(&self, index: usize) -> Option<SharedCharacters> {
        let before = self.characters.get(index.checked_sub(1)?)?;
        let after = self.characters.get(index)?;
        let is_shared = before.glyph?.position == after.glyph?.position;
        is_shared.then_some(SharedCharacters {
            before: before.character,
            after: after.character,
        })
    }
}

/// Glyphs that are drawn over others.
trait RepeatedGlyphs {
    /// Whether `next`, which is drawn after this, is where the text was already, by more than
    /// `tolerance`.
    fn is_repeated_by(&self, next: &Self, tolerance: f32) -> bool;
}

impl RepeatedGlyphs for ParagraphCharacter {
    fn is_repeated_by(&self, next: &Self, tolerance: f32) -> bool {
        let (Some(glyph), Some(next_glyph)) = (&self.glyph, &next.glyph) else {
            return false;
        };
        if glyph.position == next_glyph.position {
            return false;
        }
        let distance = next_glyph.start.x - glyph.start.x;
        distance < -tolerance || (self.character == next.character && distance < tolerance)
    }
}
