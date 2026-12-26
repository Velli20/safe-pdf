//! Paragraphs.

use crate::{
    layout_character::LayoutCharacter,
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
}

impl Paragraph {
    /// A body paragraph of `text` in one style.
    #[must_use]
    pub fn new(text: impl Into<String>, style: TextStyle) -> Self {
        Self {
            runs: vec![TextRun {
                text: text.into(),
                style,
            }],
            style: ParagraphStyle::default(),
            role: StructureRole::Paragraph,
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
