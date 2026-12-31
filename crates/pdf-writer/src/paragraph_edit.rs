//! Changes to the text of a paragraph.

use std::ops::Range;

use pdf_font_embedding::EmbeddedFont;
use pdf_graphics::TextAlignment;
use pdf_object_writer::ObjectRef;
use pdf_page_content::{
    PageContent, PageObjectId, ParagraphId, ParagraphText, PlacedGlyph, RowExtent, TextColumn,
    TextParagraph,
};
use unicode_bidi::BidiInfo;

use crate::{
    common_ends::CommonEnds,
    error::{WriteError, WriteResult},
    layout_character::{LayoutCharacter, SOFT_HYPHEN},
};

/// The distance between the baselines of a paragraph with a single row, as a multiple of the font
/// size.
const USUAL_SPACING: f32 = 1.2;
/// How much wider than a single row its column has to be to tell where rows end, in fractions of
/// the font size.
const LEAST_WIDER: f32 = 0.1;

/// New text for part of a paragraph.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParagraphReplacement {
    /// The characters it replaces, among those of the [`ParagraphText`]. An empty range inserts.
    pub characters: Range<usize>,
    /// The new text. Line breaks and tabs in it become spaces, and soft hyphens are left out.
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

/// Where the rows of a paragraph start and end.
#[derive(Debug, Clone, Copy)]
pub(crate) struct RowArea {
    /// Where rows start.
    pub(crate) left: f32,
    /// Where rows end; infinite when nothing tells.
    pub(crate) right: f32,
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
    /// The area they fill.
    pub(crate) area: RowArea,
    /// The distance between the baselines of rows that are added.
    pub(crate) line_spacing: f32,
}

/// A paragraph that can be changed.
pub(crate) struct EditableParagraph<'a> {
    /// The column it is in.
    column: &'a TextColumn,
    /// The paragraph.
    paragraph: &'a TextParagraph,
    /// Its text.
    pub(crate) text: ParagraphText,
}

impl<'a> EditableParagraph<'a> {
    /// Reads `paragraph`, one of those of `column`, which is part of `content`.
    ///
    /// # Errors
    /// Fails when it cannot be laid out again.
    pub(crate) fn read(
        content: &PageContent,
        column: &'a TextColumn,
        paragraph: &'a TextParagraph,
    ) -> WriteResult<Self> {
        let text = content
            .paragraph_text(paragraph)
            .ok_or(WriteError::UnknownText)?;
        let shown = |id| content.object(id)?.text();
        let is_vertical = text
            .objects()
            .filter_map(shown)
            .any(|text| !text.is_horizontal());
        if is_vertical {
            return Err(WriteError::UneditableObject("its text runs top to bottom"));
        }
        if BidiInfo::new(&text.text(), None).has_rtl() {
            return Err(WriteError::UneditableObject("its text runs right to left"));
        }
        if text.is_drawn_twice() {
            return Err(WriteError::UneditableObject("its text is drawn twice"));
        }
        Ok(Self {
            column,
            paragraph,
            text,
        })
    }

    /// Reads the paragraph `id` of `columns`, which are those of `content`.
    ///
    /// # Errors
    /// Fails when there is none, or it cannot be laid out again.
    pub(crate) fn find(
        content: &PageContent,
        columns: &'a [TextColumn],
        id: ParagraphId,
    ) -> WriteResult<Self> {
        let column = columns.get(id.column).ok_or(WriteError::UnknownText)?;
        let paragraph = column.paragraphs.get(id.index);
        Self::read(content, column, paragraph.ok_or(WriteError::UnknownText)?)
    }

    /// Prepares to make `replacements`; `None` when they change nothing.
    ///
    /// # Errors
    /// Fails when there is no such text, it cannot be laid out again, or replacements overlap.
    pub(crate) fn replace(
        &self,
        replacements: &[ParagraphReplacement],
        fallback: Option<ObjectRef<EmbeddedFont>>,
    ) -> WriteResult<Option<ParagraphEdit>> {
        let mut changes = Vec::new();
        for replacement in replacements {
            changes.extend(replacement.change(&self.text)?);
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

        let last = self.text.rows.last().ok_or(WriteError::UnknownText)?;
        let line_spacing = self.paragraph.line_spacing;
        Ok(Some(ParagraphEdit {
            line_spacing: line_spacing.unwrap_or(USUAL_SPACING * last.size),
            alignment: self.paragraph.alignment.unwrap_or(TextAlignment::Start),
            area: self.area().ok_or(WriteError::UnknownText)?,
            changes,
            fallback,
            text: self.text.clone(),
        }))
    }

    /// Finds where rows start and end.
    fn area(&self) -> Option<RowArea> {
        let rows = 0..self.text.rows.len();
        let extents: Vec<RowExtent> = rows.filter_map(|row| self.text.row_extent(row)).collect();
        let (first, others) = extents.split_first()?;
        if others.is_empty() {
            let column = self.text.frame.transform().map_rect(&self.column.bounds);
            let size = self.text.rows.first()?.size;
            let is_wider = column.right > first.end + LEAST_WIDER * size;
            return Some(RowArea {
                left: first.start,
                right: if is_wider {
                    column.right
                } else {
                    f32::INFINITY
                },
            });
        }
        // The first row can be indented, unless rows are not set against their start.
        let unindented = match self.paragraph.alignment {
            Some(TextAlignment::Center | TextAlignment::End) => &extents,
            _ => others,
        };
        let starts = unindented.iter().map(|extent| extent.start);
        let ends = extents.iter().map(|extent| extent.end);
        Some(RowArea {
            left: starts.fold(f32::INFINITY, f32::min),
            right: ends.fold(f32::NEG_INFINITY, f32::max),
        })
    }
}

impl ParagraphEdit {
    /// Whether it changes the object `id`.
    pub(crate) fn contains(&self, id: PageObjectId) -> bool {
        self.text.objects().any(|object| object == id)
    }
}

impl ParagraphReplacement {
    /// The change that it makes to `paragraph`; `None` when it makes none.
    fn change(&self, paragraph: &ParagraphText) -> WriteResult<Option<ParagraphChange>> {
        let old = paragraph.text_in(self.characters.clone());
        let old = old.ok_or(WriteError::UnknownText)?;
        let new = self.text.replace(
            |character: char| character.ends_line() || character == '\t',
            " ",
        );
        let common = CommonEnds::new(&old, &new);
        let changed = common.trim(&self.characters);
        let new = common.trim_text(&new).replace(SOFT_HYPHEN, "");
        if changed.is_empty() && new.is_empty() {
            return Ok(None);
        }
        if BidiInfo::new(&new, None).has_rtl() {
            return Err(WriteError::UneditableObject("its text runs right to left"));
        }

        // A glyph that shows several characters can only be replaced as a whole.
        let Range { start, end } = paragraph.whole_glyphs(&changed);
        if start < paragraph.text_start {
            return Err(WriteError::UneditableObject("it is a list marker"));
        }
        let before = paragraph.text_in(start..changed.start).unwrap_or_default();
        let after = paragraph.text_in(changed.end..end).unwrap_or_default();
        let model = paragraph.model_for(&(start..end));
        Ok(Some(ParagraphChange {
            characters: start..end,
            text: before + &new + &after,
            model: model.ok_or(WriteError::UnknownText)?,
        }))
    }
}
