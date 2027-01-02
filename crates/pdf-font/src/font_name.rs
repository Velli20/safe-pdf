//! What the names of fonts state about them.

/// The parts of names that state a slant.
const ITALIC_WORDS: [&str; 3] = ["italic", "oblique", "slanted"];
/// The parts that say nothing about the family. Those of a foundry come before those in them.
const OTHER_WORDS: [&str; 4] = ["regular", "psmt", "ps", "mt"];

/// `name` without the prefix of a subset.
pub(crate) fn without_subset_prefix(name: &str) -> &str {
    match name.split_once('+') {
        Some((prefix, name)) if prefix.len() == 6 => name,
        _ => name,
    }
}

/// The name of a font, from which the words that state its style are taken one by one.
pub(crate) struct FontName {
    /// The family, in small letters, with the words not taken yet.
    family: String,
    /// What follows a separator, in small letters.
    style: String,
}

impl FontName {
    /// Reads the font name `name`, which can start with the prefix of a subset.
    pub(crate) fn read(name: &[u8]) -> Self {
        let name = String::from_utf8_lossy(name);
        let name = without_subset_prefix(&name);
        // The style mostly follows a separator. Without one, as in `TimesBold`, it is part of the
        // name.
        let (family, style) = name.split_once(['-', ',']).unwrap_or((name, ""));
        let mut name = Self {
            family: family.to_ascii_lowercase(),
            style: style.to_ascii_lowercase(),
        };
        for word in OTHER_WORDS {
            name.states(word);
        }
        name
    }

    /// Reads the family name `family`, whose hyphens do not separate a style.
    pub(crate) fn of_family(family: &str) -> Self {
        Self::read(family.replace(['-', ','], "").as_bytes())
    }

    /// Whether the name has `word`, which is then no longer part of the family.
    pub(crate) fn states(&mut self, word: &str) -> bool {
        let family = self.family.trim_end();
        let rest = family.strip_suffix(word).filter(|rest| !rest.is_empty());
        if let Some(length) = rest.map(str::len) {
            self.family.truncate(length);
            return true;
        }
        self.style.contains(word)
    }

    /// Whether the name states a slant.
    pub(crate) fn states_slant(&mut self) -> bool {
        let mut is_stated = false;
        for word in ITALIC_WORDS {
            is_stated |= self.states(word);
        }
        is_stated
    }

    /// The name of the family without the words taken from it, in small letters and digits only.
    pub(crate) fn into_family(mut self) -> String {
        self.family
            .retain(|character| character.is_ascii_alphanumeric());
        self.family
    }
}
