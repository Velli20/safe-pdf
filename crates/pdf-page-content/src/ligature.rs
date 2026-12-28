//! Characters that stand for several letters.

/// A character that can be a ligature of Latin letters.
///
/// Fonts often name the glyph of such a ligature by its own character, while users search for the
/// letters.
pub(crate) struct Ligature(pub(crate) char);

impl Ligature {
    /// The letters it stands for, or the character itself when it is no ligature.
    pub(crate) fn letters(self) -> impl Iterator<Item = char> {
        let letters = match self.0 {
            '\u{FB00}' => "ff",
            '\u{FB01}' => "fi",
            '\u{FB02}' => "fl",
            '\u{FB03}' => "ffi",
            '\u{FB04}' => "ffl",
            '\u{FB05}' | '\u{FB06}' => "st",
            _ => "",
        };
        let itself = letters.is_empty().then_some(self.0);
        letters.chars().chain(itself)
    }
}
