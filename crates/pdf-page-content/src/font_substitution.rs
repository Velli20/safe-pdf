//! Fonts that are drawn instead of those a document asks for.

use std::collections::{BTreeMap, BTreeSet};

use pdf_font::SubstituteFont;
use pdf_text_engine::FontSystem;

use crate::text_object::TextObject;

/// A font that is drawn instead of one that a document asks for.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
pub struct FontSubstitution {
    /// The name that the document gives the font it asks for, without the prefix of a subset.
    pub wanted: String,
    /// The font that is drawn.
    #[cfg_attr(feature = "serde", serde(flatten))]
    pub font: SubstituteFont,
    /// Whether the font the document asks for cannot be used at all, because it is not embedded or
    /// damaged. Otherwise it only lacks the `characters`.
    pub is_whole_font: bool,
    /// The characters that are drawn in it. Codes that the document does not name are left out.
    #[cfg_attr(feature = "serde", serde(serialize_with = "serialize_as_text"))]
    pub characters: BTreeSet<char>,
}

/// Writes `characters` as one string.
#[cfg(feature = "serde")]
fn serialize_as_text<S: serde::Serializer>(
    characters: &BTreeSet<char>,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    serializer.serialize_str(&characters.iter().collect::<String>())
}

/// The fonts that are drawn instead of others, each pair once.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
pub struct SubstitutedFonts(Vec<FontSubstitution>);

impl SubstitutedFonts {
    /// The substitutions, in the order they were found.
    pub fn iter(&self) -> impl Iterator<Item = &FontSubstitution> {
        self.0.iter()
    }

    /// Whether all text is drawn in its own font.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Adds the fonts that `text`, which was read with `fonts`, is drawn in instead of its own.
    pub(crate) fn add_text(&mut self, text: &TextObject, fonts: &FontSystem) {
        let Some(font) = &text.font else {
            return;
        };
        let handle = &font.handle;
        let mut faces: BTreeMap<_, BTreeSet<char>> = BTreeMap::new();
        for glyph in text.painted_glyphs().filter(|glyph| glyph.is_visible()) {
            if glyph.fallback.is_some() || handle.uses_substitute() {
                let characters = glyph.unicode.as_slice().iter().copied();
                faces.entry(glyph.fallback).or_default().extend(characters);
            }
        }
        for (fallback, characters) in faces {
            let face = fallback.unwrap_or_else(|| handle.primary().id());
            if let Some(font) = fonts.substitute_face(handle, face) {
                self.add(FontSubstitution {
                    wanted: handle.traits().name.clone(),
                    font,
                    is_whole_font: handle.uses_substitute(),
                    characters,
                });
            }
        }
    }

    /// Adds `found`, together with one of the same fonts if there is any.
    fn add(&mut self, found: FontSubstitution) {
        let same = self.0.iter_mut().find(|known| {
            known.wanted == found.wanted
                && known.font == found.font
                && known.is_whole_font == found.is_whole_font
        });
        match same {
            Some(known) => known.characters.extend(found.characters),
            None => self.0.push(found),
        }
    }
}

impl IntoIterator for SubstitutedFonts {
    type Item = FontSubstitution;
    type IntoIter = std::vec::IntoIter<FontSubstitution>;

    fn into_iter(self) -> Self::IntoIter {
        self.0.into_iter()
    }
}

impl Extend<FontSubstitution> for SubstitutedFonts {
    fn extend<I: IntoIterator<Item = FontSubstitution>>(&mut self, substitutions: I) {
        for found in substitutions {
            self.add(found);
        }
    }
}
