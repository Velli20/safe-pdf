//! Characters that no available font has.

use std::collections::{BTreeMap, BTreeSet};

use unicode_script::{Script, UnicodeScript};

/// Characters that cannot be drawn until a font that has them is added with
/// [`FontSystem::add_fallback_font`](crate::FontSystem::add_fallback_font).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MissingCharacters {
    /// The characters, without those that show nothing.
    characters: BTreeSet<char>,
}

impl MissingCharacters {
    /// Whether nothing is missing.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.characters.is_empty()
    }

    /// The characters in the order of their code points.
    pub fn characters(&self) -> impl Iterator<Item = char> + '_ {
        self.characters.iter().copied()
    }

    /// The characters of each script, by its ISO 15924 code, such as `Hebr` or `Hani`. Those
    /// that several scripts share, such as punctuation, are listed under `Zyyy`.
    #[must_use]
    pub fn by_script(&self) -> BTreeMap<&'static str, String> {
        let mut scripts: BTreeMap<_, String> = BTreeMap::new();
        for character in self.characters() {
            let script = character.script().short_name();
            scripts.entry(script).or_default().push(character);
        }
        scripts
    }
}

impl Extend<char> for MissingCharacters {
    /// Adds `characters`, except those that show nothing and those that no font can be found
    /// for because Unicode does not say what they are.
    fn extend<I: IntoIterator<Item = char>>(&mut self, characters: I) {
        let shown = characters.into_iter().filter(|character| {
            !character.is_whitespace()
                && !character.is_control()
                && !is_format_character(*character)
                && *character != char::REPLACEMENT_CHARACTER
                && character.script() != Script::Unknown
        });
        self.characters.extend(shown);
    }
}

/// Whether `character` only affects the characters around it.
fn is_format_character(character: char) -> bool {
    matches!(
        character,
        '\u{AD}'
            | '\u{200B}'..='\u{200F}'
            | '\u{202A}'..='\u{202E}'
            | '\u{2060}'..='\u{206F}'
            | '\u{FE00}'..='\u{FE0F}'
            | '\u{FEFF}'
            | '\u{E0000}'..='\u{E0FFF}'
    )
}
