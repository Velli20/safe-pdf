//! Changes to the text of a paragraph.

use std::ops::Range;

use crate::{
    common_ends::CommonEnds,
    error::{WriteError, WriteResult},
    layout_character::{LayoutCharacter, SOFT_HYPHEN},
    paragraph_style::{
        CharacterStyle, Look, ParagraphChanges, RedrawnCharacters, StyledCharacters,
    },
    row_baselines::RowSpacing,
    row_spaces::RowSpaces,
};
use pdf_font_embedding::EmbeddedFont;
use pdf_graphics::TextAlignment;
use pdf_object_writer::ObjectRef;
use pdf_page_content::{
    PageContent, PageObjectId, ParagraphId, ParagraphText, PlacedGlyph, RowExtent, TextColumn,
    TextParagraph,
};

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

/// Where the rows of a paragraph start and end, in the direction it is read in: for text from right
/// to left, positions along the rows have the opposite sign.
#[derive(Debug, Clone, Copy)]
pub(crate) struct RowArea {
    /// Where rows start.
    pub(crate) start: f32,
    /// Where rows end; infinite when nothing tells.
    pub(crate) end: f32,
}

/// The changes to a paragraph, and the area that its rows fill.
#[derive(Debug, Clone)]
pub(crate) struct ParagraphEdit {
    /// The text before the changes.
    pub(crate) text: ParagraphText,
    /// The changes to the text, in order.
    pub(crate) changes: Vec<ParagraphChange>,
    /// The new looks of characters, in order.
    styles: Vec<StyledCharacters>,
    /// Draws what the fonts of the text cannot.
    pub(crate) fallback: Option<ObjectRef<EmbeddedFont>>,
    /// How the rows fill the width.
    pub(crate) alignment: TextAlignment,
    /// Whether that changes.
    pub(crate) changes_alignment: bool,
    /// Whether the spaces of the paragraph were widened to fill its rows.
    pub(crate) has_widened_spaces: bool,
    /// Whether the line of each row was broken on purpose.
    early_ends: Vec<bool>,
    /// How narrow spaces can get to fit another word on a row, in fractions of their usual width.
    pub(crate) narrowest_space: f32,
    /// Whether the rows were not set against their start before.
    pub(crate) was_centered: bool,
    /// The area they fill.
    pub(crate) area: RowArea,
    /// The distances between the rows.
    pub(crate) spacing: RowSpacing,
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

    /// Prepares to make `changes`; `None` when they change nothing.
    ///
    /// # Errors
    /// Fails when there is no such text, it cannot be laid out again, or changes overlap.
    pub(crate) fn change(
        &self,
        changes: &ParagraphChanges,
        fallback: Option<ObjectRef<EmbeddedFont>>,
    ) -> WriteResult<Option<ParagraphEdit>> {
        let replacements = self.replacements(&changes.replacements)?;
        let styles = self.styles(&changes.styles)?;
        let before = self.paragraph.alignment;
        let alignment = changes.alignment.map(|new| self.relative(new));
        let alignment = alignment.filter(|new| before != Some(*new));
        let is_unchanged = replacements.is_empty()
            && styles.is_empty()
            && alignment.is_none()
            && changes.line_spacing.is_none();
        if is_unchanged {
            return Ok(None);
        }

        let last = self.text.rows.last().ok_or(WriteError::UnknownText)?;
        let spacing = RowSpacing::new(self.paragraph.line_spacing, last.size, changes.line_spacing);
        let changes_alignment = alignment.is_some();
        let alignment = alignment.or(before).unwrap_or(TextAlignment::Start);
        let was_centered = matches!(before, Some(TextAlignment::Center | TextAlignment::End));
        let early_ends = self.text.early_ends(!was_centered);
        Ok(Some(ParagraphEdit {
            spacing: spacing?,
            alignment,
            changes_alignment,
            has_widened_spaces: before == Some(TextAlignment::Justify),
            narrowest_space: if before == Some(TextAlignment::Justify)
                && alignment == TextAlignment::Justify
            {
                self.text.narrowest_space()
            } else {
                1.0
            },
            was_centered,
            area: self
                .area(alignment, &early_ends)
                .ok_or(WriteError::UnknownText)?,
            early_ends,
            changes: replacements,
            styles,
            fallback,
            text: self.text.clone(),
        }))
    }

    /// The changes that `replacements` make, in order.
    fn replacements(
        &self,
        replacements: &[ParagraphReplacement],
    ) -> WriteResult<Vec<ParagraphChange>> {
        let mut changes = Vec::new();
        for replacement in replacements {
            changes.extend(replacement.change(&self.text)?);
        }
        changes.sort_by_key(|change| change.characters.start);
        let overlaps = changes.array_windows().any(|[change, next]| {
            next.characters.start < change.characters.end
                || next.characters.start == change.characters.start
        });
        if overlaps {
            return Err(WriteError::OverlappingTextEdits);
        }
        Ok(changes)
    }

    /// Those of `styles` that change something, in order.
    fn styles(&self, styles: &[StyledCharacters]) -> WriteResult<Vec<StyledCharacters>> {
        let mut changed = Vec::new();
        for style in styles {
            changed.extend(style.within(&self.text)?);
        }
        changed.sort_by_key(|style| style.characters.start);
        let mut following = changed.array_windows();
        if following.any(|[style, next]| next.characters.start < style.characters.end) {
            return Err(WriteError::OverlappingTextEdits);
        }
        Ok(changed)
    }

    /// The alignment `alignment` relative to the direction the text is read in.
    fn relative(&self, alignment: TextAlignment) -> TextAlignment {
        let start_side = if self.text.is_right_to_left {
            TextAlignment::Right
        } else {
            TextAlignment::Left
        };
        match alignment {
            _ if alignment == start_side => TextAlignment::Start,
            TextAlignment::Left | TextAlignment::Right => TextAlignment::End,
            _ => alignment,
        }
    }

    /// Where the text of the column starts and ends.
    fn column_area(&self) -> RowArea {
        let column = self.text.frame.transform().map_rect(&self.column.bounds);
        self.text.in_reading_direction(RowExtent {
            start: column.left,
            end: column.right,
        })
    }

    /// Finds where rows start and end when they are set as `alignment` tells. `early_ends` tells which
    /// ones end before they have to.
    fn area(&self, alignment: TextAlignment, early_ends: &[bool]) -> Option<RowArea> {
        let rows = 0..self.text.rows.len();
        let extents: Vec<RowArea> = rows.filter_map(|row| self.text.row_area(row)).collect();
        let (first, others) = extents.split_first()?;
        if others.is_empty() {
            let column = self.column_area();
            let size = self.text.rows.first()?.size;
            // Rows that are not set against their start need to know where they end.
            let is_measured = matches!(alignment, TextAlignment::Center | TextAlignment::End);
            if is_measured {
                return Some(RowArea {
                    start: column.start.min(first.start),
                    end: column.end.max(first.end),
                });
            }
            let is_wider = column.end > first.end + LEAST_WIDER * size;
            return Some(RowArea {
                start: first.start,
                end: if is_wider { column.end } else { f32::INFINITY },
            });
        }
        // The first row can be indented, unless rows are not set against their start.
        let unindented = match self.paragraph.alignment {
            Some(TextAlignment::Center | TextAlignment::End) => &extents,
            _ => others,
        };
        let starts = unindented.iter().map(|extent| extent.start);
        let ends = extents.iter().map(|extent| extent.end);
        let end = ends.fold(f32::NEG_INFINITY, f32::max);
        let is_ragged = matches!(self.paragraph.alignment, None | Some(TextAlignment::Start));
        // No row has to be as wide as the area then, but others of the column can be.
        let widest = self
            .column_area()
            .end
            .min(self.text.largest_end(early_ends));
        Some(RowArea {
            start: starts.fold(f32::INFINITY, f32::min),
            end: if is_ragged { end.max(widest) } else { end },
        })
    }
}

/// Positions in the direction that a paragraph is read in.
pub(crate) trait ReadingDirection {
    /// The place of `extent` in that direction.
    fn in_reading_direction(&self, extent: RowExtent) -> RowArea;

    /// Where the text of the row with this `index` is in that direction; `None` when none of it is
    /// visible.
    fn row_area(&self, index: usize) -> Option<RowArea>;
}

impl ReadingDirection for ParagraphText {
    fn in_reading_direction(&self, extent: RowExtent) -> RowArea {
        let RowExtent { start, end } = extent;
        if self.is_right_to_left {
            return RowArea {
                start: -end,
                end: -start,
            };
        }
        RowArea { start, end }
    }

    fn row_area(&self, index: usize) -> Option<RowArea> {
        Some(self.in_reading_direction(self.row_extent(index)?))
    }
}

impl ParagraphEdit {
    /// Whether it changes the object `id`.
    pub(crate) fn contains(&self, id: PageObjectId) -> bool {
        self.text.objects().any(|object| object == id)
    }

    /// The new look of the character with this `index`.
    pub(crate) fn style_at(&self, index: usize) -> Option<&CharacterStyle> {
        let mut styles = self.styles.iter();
        let found = styles.find(|styled| styled.characters.contains(&index))?;
        Some(&found.style)
    }

    /// The new look of the text that `change` adds.
    pub(crate) fn style_of(&self, change: &ParagraphChange) -> Option<&CharacterStyle> {
        let Range { start, end } = change.characters;
        // Inserted text continues what is before it.
        let is_inserted = start == end && start > self.text.text_start;
        self.style_at(if is_inserted {
            start.saturating_sub(1)
        } else {
            start
        })
    }

    /// How the character with this `index`, which `glyph` shows, differs from before.
    pub(crate) fn look_at(
        &self,
        index: usize,
        glyph: &PlacedGlyph,
        content: &PageContent,
    ) -> Look<'_> {
        let Some(style) = self.style_at(index) else {
            return Look::UNCHANGED;
        };
        let object = content.object(glyph.position.object);
        let size = object.and_then(pdf_page_content::PageObject::font_size);
        style.look(size.unwrap_or_default())
    }

    /// Whether the row with this `index` has characters with a new look.
    pub(crate) fn restyles_row(&self, index: usize) -> bool {
        let Some(row) = self.text.rows.get(index) else {
            return false;
        };
        let mut styles = self.styles.iter();
        styles.any(|styled| {
            styled.characters.start < row.characters.end
                && row.characters.start < styled.characters.end
        })
    }

    /// Whether the line that ends with the row with this `index` was broken on purpose, and the
    /// changes do not join it to the next one.
    pub(crate) fn keeps_break_after(&self, index: usize) -> bool {
        let ends_early = self.early_ends.get(index).copied().unwrap_or_default();
        let Some(row) = self.text.rows.get(index).filter(|_| ends_early) else {
            return false;
        };
        let end = row.characters.end;
        let last = end.saturating_sub(1);
        let ends_with_space = self
            .text
            .characters
            .get(last)
            .is_some_and(|last| last.character.is_whitespace());
        let joins = |change: &ParagraphChange| {
            let Range { start, end: after } = change.characters;
            let removes_space = ends_with_space && start <= last && after == end;
            (start <= end && after > end) || removes_space
        };
        !self.changes.iter().any(joins)
    }

    /// Whether characters get another color.
    pub(crate) fn recolors(&self) -> bool {
        let mut styles = self.styles.iter();
        styles.any(|styled| styled.style.color.is_some())
    }

    /// Whether lines are broken again, instead of keeping what is on each.
    pub(crate) fn breaks_lines(&self) -> bool {
        let mut styles = self.styles.iter();
        !self.changes.is_empty() || styles.any(|styled| styled.style.moves_text())
    }

    /// The rows from the first to the last one whose text is placed again; none after the last row
    /// when no text moves along its row.
    pub(crate) fn changed_rows(&self) -> Range<usize> {
        let count = self.text.rows.len();
        if self.changes_alignment {
            return 0..count;
        }
        let styles = self.styles.iter();
        let styles = styles.filter(|styled| styled.style.moves_text());
        let styles = styles.map(|styled| &styled.characters);
        let changes = self.changes.iter().map(|change| &change.characters);
        let characters = changes.chain(styles);
        let changed = characters
            .cloned()
            .reduce(|all, characters| all.start.min(characters.start)..all.end.max(characters.end));
        let Some(Range { start, end }) = changed else {
            return count..count;
        };
        // The space between two rows belongs to the first one, unless text is inserted there.
        let row_of = |character: usize| {
            let rows = &self.text.rows;
            let after = rows.partition_point(|row| row.characters.start <= character);
            after.saturating_sub(1)
        };
        let last = end.saturating_sub(1).max(start);
        row_of(start)..row_of(last).saturating_add(1)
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
        // A glyph that shows several characters can only be replaced as a whole.
        let whole = paragraph.whole_glyphs(&changed);
        let Range { start, end } = whole.with_joined_letters(paragraph);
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
