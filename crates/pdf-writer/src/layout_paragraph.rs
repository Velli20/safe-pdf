//! Paragraphs.

use crate::{
    layout_character::LayoutCharacter,
    layout_link::TextLink,
    layout_style::{ParagraphStyle, TextStyle},
    structure_role::StructureRole,
};

/// Text in one style.
#[derive(Debug, Clone, PartialEq)]
pub struct TextRun {
    /// The text.
    pub text: String,
    /// Its appearance.
    pub style: TextStyle,
    /// What it opens when it is clicked. Neighboring runs with the same link are one link.
    pub link: Option<TextLink>,
}

impl TextRun {
    /// Text that is not a link.
    #[must_use]
    pub fn new(text: impl Into<String>, style: TextStyle) -> Self {
        Self {
            text: text.into(),
            style,
            link: None,
        }
    }
}

/// A paragraph or heading.
#[derive(Debug, Clone, PartialEq)]
pub struct Paragraph {
    /// The text, in logical order.
    pub runs: Vec<TextRun>,
    /// The arrangement of its lines.
    pub style: ParagraphStyle,
    /// What it is in the document's structure, such as a paragraph or a heading.
    pub role: StructureRole,
    /// A name for the place where it starts, which links can lead to. It is left out in
    /// repeated table headers and in page headers and footers.
    pub destination: Option<String>,
}

impl Paragraph {
    /// A body paragraph of `text` in one style.
    #[must_use]
    pub fn new(text: impl Into<String>, style: TextStyle) -> Self {
        Self {
            runs: vec![TextRun::new(text, style)],
            style: ParagraphStyle::default(),
            role: StructureRole::Paragraph,
            destination: None,
        }
    }

    /// The text of all runs, with tabs and other control characters replaced by spaces. Every
    /// character keeps its position.
    pub(crate) fn text(&self) -> String {
        self.runs
            .iter()
            .flat_map(|run| run.text.chars())
            .map(|character| {
                if character.is_ascii_control() && !character.ends_line() {
                    ' '
                } else {
                    character
                }
            })
            .collect()
    }
}
