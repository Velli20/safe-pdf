/// How lines fill the width available to them.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum TextAlignment {
    /// Against the side the text starts from.
    #[default]
    Start,
    /// Centered.
    Center,
    /// Against the side the text ends at.
    End,
    /// Against the left side, whichever way the text runs.
    Left,
    /// Against the right side, whichever way the text runs.
    Right,
    /// Stretched to both sides by widening the spaces between words, except for the last line
    /// and those before a line break in the text.
    Justify,
}

impl TextAlignment {
    /// A lower-case word for the alignment.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Start => "start",
            Self::Center => "center",
            Self::End => "end",
            Self::Left => "left",
            Self::Right => "right",
            Self::Justify => "justify",
        }
    }
}
