//! Changes to paragraphs that the browser host requests, and corrections of how they were found.

use pdf_font::FontSource;
use pdf_graphics::TextAlignment;
use pdf_page_content::{PageContent, ParagraphCorrection, ParagraphId, TextColumn};
use pdf_writer::{
    CharacterStyle, ColorSpec, FontWeight, PageContentEditor, ParagraphChanges, StyledCharacters,
    TextFace, WriteError, WriteResult,
};
use serde::Deserialize;

use crate::{
    error::{WebError, WebResult},
    new_content::{NewTextFonts, WebFont},
    paragraph::{WebParagraphId, WebParagraphReplacement},
};

/// Changes to one paragraph, as the host sends them in JSON. What is left out stays as it is.
#[derive(Debug, Clone, Deserialize)]
pub struct WebParagraphChange {
    /// The paragraph, among those after `corrections`.
    pub paragraph: WebParagraphId,
    /// The corrections that the host read the paragraphs with.
    #[serde(default)]
    pub corrections: WebParagraphCorrections,
    /// New text, whose places do not overlap.
    #[serde(default)]
    pub replacements: Vec<WebParagraphReplacement>,
    /// New looks of parts that do not overlap, with their places before the replacements.
    #[serde(default)]
    pub styles: Vec<WebStyledCharacters>,
    /// How its rows fill the width.
    pub alignment: Option<WebAlignment>,
    /// The distance between its baselines, in points.
    pub line_spacing: Option<f32>,
}

/// A new look of part of a paragraph.
#[derive(Debug, Clone, Deserialize)]
pub struct WebStyledCharacters {
    /// The index of its first character, among the Unicode characters of the paragraph.
    pub start: usize,
    /// The index after the last one.
    pub end: usize,
    /// The look.
    #[serde(flatten)]
    pub style: WebCharacterStyle,
}

/// The look of characters. What is left out stays as it is.
#[derive(Debug, Clone, Deserialize)]
pub struct WebCharacterStyle {
    /// The font. Characters it lacks keep theirs.
    pub font: Option<WebFont>,
    /// The weight of their own font, unless `font` is given.
    pub weight: Option<WebFontWeight>,
    /// The size, in points.
    pub font_size: Option<f32>,
    /// The red, green and blue components of the color, from 0 to 1.
    pub color: Option<[f32; 3]>,
}

/// How heavy a font is.
#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WebFontWeight {
    /// Not bold.
    Regular,
    /// Bold.
    Bold,
}

/// How rows fill the width of their paragraph.
#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WebAlignment {
    /// Against the side that they are read from.
    Start,
    /// In the middle.
    Center,
    /// Against the side that they are read towards.
    End,
    /// Against the left side.
    Left,
    /// Against the right side.
    Right,
    /// Filling the width, except for the last one.
    Justify,
}

/// Corrections of the paragraphs that were found on a page, which are made in order.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(transparent)]
pub struct WebParagraphCorrections(pub Vec<WebParagraphCorrection>);

/// A correction, which names paragraphs as they are after the ones before it.
#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WebParagraphCorrection {
    /// Appends the rows of one paragraph to another.
    Join {
        /// The paragraph that comes first.
        first: WebParagraphId,
        /// The one that continues it.
        next: WebParagraphId,
    },
    /// Divides a paragraph in two.
    Split {
        /// The paragraph.
        paragraph: WebParagraphId,
        /// The index of the row that starts the second one.
        row: usize,
    },
}

impl WebParagraphChange {
    /// The programs of the fonts of its `styles` that have one, in their order, taken from `fonts`.
    ///
    /// # Errors
    /// Fails when one is unknown or not available.
    pub(crate) fn fonts(&self, fonts: &NewTextFonts) -> WebResult<Vec<FontSource>> {
        let chosen = self.styles.iter().filter_map(|styled| styled.style.font);
        let programs = chosen.map(|font| {
            let program = fonts.program(font)?;
            program.ok_or(WebError::InvalidInput("the bundled fonts are left out"))
        });
        programs.collect()
    }

    /// Makes the change to `page`. `fonts` is what [`Self::fonts`] returned.
    pub(crate) fn apply(
        &self,
        page: &mut PageContentEditor<'_>,
        fonts: &[FontSource],
    ) -> WriteResult<()> {
        let mut fonts = fonts.iter();
        let mut styles = Vec::with_capacity(self.styles.len());
        for WebStyledCharacters { start, end, style } in &self.styles {
            let face = match style.font.and_then(|_| fonts.next()) {
                Some(font) => Some(TextFace::Embedded(page.assets().embed_font(font.clone())?)),
                None => style.weight.map(|weight| TextFace::Weight(weight.into())),
            };
            styles.push(StyledCharacters {
                characters: *start..*end,
                style: CharacterStyle {
                    face,
                    size: style.font_size,
                    color: style.color.map(ColorSpec::Rgb),
                },
            });
        }
        let changes = ParagraphChanges {
            replacements: self.replacements.iter().map(Into::into).collect(),
            styles,
            alignment: self.alignment.map(Into::into),
            line_spacing: self.line_spacing,
        };
        let columns = self.corrections.columns(page.content());
        let columns = columns.ok_or(WriteError::UnknownText)?;
        let column = columns.get(self.paragraph.column);
        let column = column.ok_or(WriteError::UnknownText)?;
        page.change_paragraph(column, self.paragraph.index, &changes, None)
    }
}

impl WebParagraphCorrections {
    /// Decodes corrections from JSON; none when there is none.
    ///
    /// # Errors
    /// Fails when `json` is not a list of them.
    pub fn from_json(json: Option<&str>) -> WebResult<Self> {
        match json {
            Some(json) => Ok(serde_json::from_str(json)?),
            None => Ok(Self::default()),
        }
    }

    /// The columns of `content` after the corrections; `None` when one of them is not possible.
    pub(crate) fn columns(&self, content: &PageContent) -> Option<Vec<TextColumn>> {
        let corrections: Vec<_> = self.0.iter().copied().map(Into::into).collect();
        content.corrected_columns(&corrections)
    }
}

impl From<WebParagraphCorrection> for ParagraphCorrection {
    fn from(correction: WebParagraphCorrection) -> Self {
        match correction {
            WebParagraphCorrection::Join { first, next } => Self::Join {
                first: first.into(),
                next: next.into(),
            },
            WebParagraphCorrection::Split { paragraph, row } => Self::Split {
                paragraph: paragraph.into(),
                row,
            },
        }
    }
}

impl From<WebParagraphId> for ParagraphId {
    fn from(id: WebParagraphId) -> Self {
        let WebParagraphId { column, index } = id;
        Self { column, index }
    }
}

impl From<WebFontWeight> for FontWeight {
    fn from(weight: WebFontWeight) -> Self {
        match weight {
            WebFontWeight::Regular => Self::Regular,
            WebFontWeight::Bold => Self::Bold,
        }
    }
}

impl From<WebAlignment> for TextAlignment {
    fn from(alignment: WebAlignment) -> Self {
        match alignment {
            WebAlignment::Start => Self::Start,
            WebAlignment::Center => Self::Center,
            WebAlignment::End => Self::End,
            WebAlignment::Left => Self::Left,
            WebAlignment::Right => Self::Right,
            WebAlignment::Justify => Self::Justify,
        }
    }
}
