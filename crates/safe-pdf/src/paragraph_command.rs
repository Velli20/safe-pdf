//! Commands that change the look of paragraphs.

use std::{io::Write, num::ParseIntError, path::PathBuf, str::FromStr};

use pdf_graphics::TextAlignment;
use pdf_page_content::{ParagraphCorrection, ParagraphId};
use pdf_writer::{
    CharacterStyle, ColorSpec, FontWeight, ParagraphChanges, RefusedReplacement, StyledCharacters,
    TextFace, WriteError,
};
use safe_pdf::{Editor, TextQuery};

use crate::cli_error::{CliError, read_file};

/// A command that changes the look of paragraphs or parts of them.
pub(crate) enum ParagraphCommand {
    /// Changes text wherever it occurs.
    StyleText {
        /// What to find.
        query: TextQuery,
        /// Its new look.
        look: TextLook,
    },
    /// Changes a whole paragraph.
    StyleParagraph(ParagraphStyling),
}

/// The new look of text. What is `None` stays as it is.
#[derive(Default)]
pub(crate) struct TextLook {
    /// The font file.
    pub(crate) font: Option<PathBuf>,
    /// The weight, unless a font file is given.
    pub(crate) weight: Option<FontWeight>,
    /// The size, in points.
    pub(crate) size: Option<f32>,
    /// The color.
    pub(crate) color: Option<ColorSpec>,
}

/// A new look of one paragraph.
pub(crate) struct ParagraphStyling {
    /// The paragraph.
    pub(crate) paragraph: ParagraphId,
    /// A paragraph that continues it.
    pub(crate) next: Option<ParagraphId>,
    /// The index of the row from which on it is another paragraph, which stays as it is.
    pub(crate) end_row: Option<usize>,
    /// The look of its text.
    pub(crate) look: TextLook,
    /// How its rows fill the width.
    pub(crate) alignment: Option<TextAlignment>,
    /// The distance between its baselines, in points.
    pub(crate) line_spacing: Option<f32>,
}

impl ParagraphCommand {
    /// Makes the changes to the page at `page`, or for text to all pages.
    pub(crate) fn run(
        &self,
        editor: &mut Editor,
        page: Option<usize>,
        page_count: usize,
        out: &mut impl Write,
    ) -> Result<(), CliError> {
        let (query, look) = match self {
            Self::StyleText { query, look } => (query, look),
            Self::StyleParagraph(styling) => {
                return styling.apply(editor, page.unwrap_or_default());
            }
        };
        let style = look.style(editor)?;
        let pages = page.map_or(0..page_count, |page| page..page.saturating_add(1));
        let mut changed = 0_usize;
        let mut refused = 0_usize;
        for page in pages {
            let report = editor.restyle_text_reflowed(page, query, &style, None)?;
            changed = changed.saturating_add(report.replaced);
            for RefusedReplacement { spans, reason } in report.refused {
                let count = spans.len();
                refused = refused.saturating_add(count);
                let page = page.saturating_add(1);
                writeln!(out, "note: {count} not changed on page {page}: {reason}")?;
            }
        }
        if changed == 0 {
            let text = query.text.clone();
            return Err(if refused == 0 {
                CliError::TextNotFound(text)
            } else {
                CliError::TextNotChanged(text)
            });
        }
        writeln!(out, "changed {changed} occurrences")?;
        Ok(())
    }
}

impl ParagraphStyling {
    /// Changes the paragraph on the page at `page`.
    fn apply(&self, editor: &mut Editor, page: usize) -> Result<(), CliError> {
        let style = self.look.style(editor)?;
        let ParagraphId { column, index } = self.paragraph;
        let corrections = self.corrections();
        editor.edit_page(page, |page| {
            let content = page.content();
            let columns = content.corrected_columns(&corrections);
            let columns = columns.ok_or(WriteError::UnknownText)?;
            let column = columns.get(column).ok_or(WriteError::UnknownText)?;
            let paragraph = column.paragraphs.get(index);
            let text = paragraph.and_then(|paragraph| content.paragraph_text(paragraph));
            let text = text.ok_or(WriteError::UnknownText)?;
            let changes = ParagraphChanges {
                styles: vec![StyledCharacters {
                    characters: text.text_start..text.characters.len(),
                    style,
                }],
                alignment: self.alignment,
                line_spacing: self.line_spacing,
                ..ParagraphChanges::default()
            };
            page.change_paragraph(column, index, &changes, None)
        })?;
        Ok(())
    }

    /// What was found wrongly about the paragraph.
    fn corrections(&self) -> Vec<ParagraphCorrection> {
        let join = self.next.map(|next| ParagraphCorrection::Join {
            first: self.paragraph,
            next,
        });
        let split = self.end_row.map(|row| ParagraphCorrection::Split {
            paragraph: self.paragraph,
            row,
        });
        join.into_iter().chain(split).collect()
    }
}

impl TextLook {
    /// Whether it changes nothing.
    pub(crate) fn is_empty(&self) -> bool {
        let has_font = self.font.is_some() || self.weight.is_some();
        !has_font && self.size.is_none() && self.color.is_none()
    }

    /// The look, with its font embedded in the document of `editor`.
    fn style(&self, editor: &mut Editor) -> Result<CharacterStyle, CliError> {
        let face = match &self.font {
            Some(path) => Some(TextFace::Embedded(editor.embed_font(read_file(path)?)?)),
            None => self.weight.map(TextFace::Weight),
        };
        Ok(CharacterStyle {
            face,
            size: self.size,
            color: self.color.clone(),
        })
    }
}

/// A paragraph written as `COLUMN,INDEX`, as `paragraphs` lists them.
pub(crate) struct ParagraphNumber(pub(crate) ParagraphId);

impl FromStr for ParagraphNumber {
    type Err = ParseIntError;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let (column, index) = text.split_once(',').unwrap_or(("0", text));
        Ok(Self(ParagraphId {
            column: column.trim().parse()?,
            index: index.trim().parse()?,
        }))
    }
}

/// An alignment written as a word.
pub(crate) struct AlignmentName(pub(crate) TextAlignment);

impl FromStr for AlignmentName {
    type Err = String;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        Ok(Self(match text {
            "start" => TextAlignment::Start,
            "center" => TextAlignment::Center,
            "end" => TextAlignment::End,
            "left" => TextAlignment::Left,
            "right" => TextAlignment::Right,
            "justify" => TextAlignment::Justify,
            _ => return Err(format!("{text} is not an alignment")),
        }))
    }
}

/// A font weight written as a word.
pub(crate) struct WeightName(pub(crate) FontWeight);

impl FromStr for WeightName {
    type Err = String;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        Ok(Self(match text {
            "regular" => FontWeight::Regular,
            "bold" => FontWeight::Bold,
            _ => return Err(format!("{text} is not a font weight")),
        }))
    }
}
