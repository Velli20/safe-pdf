//! Characters with a meaning to line breaking.

/// Marks where a word can be divided. It only shows as a hyphen at the end of a line.
pub(crate) const SOFT_HYPHEN: char = '\u{AD}';
/// A space lines are not broken at.
const NO_BREAK_SPACE: char = '\u{A0}';

/// What a character means to line breaking.
pub(crate) trait LayoutCharacter {
    /// Whether the character ends a line and is not drawn itself.
    fn ends_line(self) -> bool;

    /// Whether the character is a space that may reach past the end of a line.
    fn hangs(self) -> bool;

    /// Whether the character is a space between words, which justification widens.
    fn separates_words(self) -> bool;

    /// Whether the character is never drawn itself, or drawn as another one.
    fn needs_no_glyph(self) -> bool;
}

impl LayoutCharacter for char {
    fn ends_line(self) -> bool {
        matches!(
            self,
            '\n' | '\r' | '\u{B}' | '\u{C}' | '\u{85}' | '\u{2028}' | '\u{2029}'
        )
    }

    fn hangs(self) -> bool {
        let keeps_width = matches!(self, NO_BREAK_SPACE | '\u{2007}' | '\u{202F}');
        self.is_whitespace() && !keeps_width && !self.ends_line()
    }

    fn separates_words(self) -> bool {
        matches!(self, ' ' | NO_BREAK_SPACE)
    }

    fn needs_no_glyph(self) -> bool {
        self.is_control() || self.ends_line() || self == SOFT_HYPHEN
    }
}
