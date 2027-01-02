//! Fonts that can be drawn instead of those of a document.

use std::sync::Arc;

use pdf_font::{Closeness, FontFace, FontMatch, FontSource, FontTraits, SubstituteFont};

/// A font that is not one of the document, loaded once so that its glyphs are too.
pub(crate) struct LoadedFont {
    /// The program the face was loaded from. This also keeps its buffer alive.
    pub(crate) source: FontSource,
    /// The face loaded from `source`.
    pub(crate) face: Arc<dyn FontFace>,
    /// Its look, unless the program does not tell.
    pub(crate) traits: Option<FontTraits>,
    /// Whether it is bundled with this library.
    pub(crate) is_bundled: bool,
}

impl LoadedFont {
    /// Describes it as a substitute for `wanted`. `widths` is how much the widths of characters
    /// differ on average, if that is known.
    pub(crate) fn as_substitute(&self, wanted: &FontTraits, widths: Option<u16>) -> SubstituteFont {
        let closeness = self.closeness_to(wanted, widths);
        SubstituteFont {
            name: match &self.traits {
                Some(traits) if !traits.name.is_empty() => traits.name.clone(),
                _ => SubstituteFont::UNNAMED.to_owned(),
            },
            closeness: closeness.map_or(FontMatch::Different, |found| found.family),
            is_bundled: self.is_bundled,
        }
    }

    /// How close it is to `wanted`, if its look is known.
    pub(crate) fn closeness_to(
        &self,
        wanted: &FontTraits,
        widths: Option<u16>,
    ) -> Option<Closeness> {
        let traits = self.traits.as_ref()?;
        Some(Closeness::new(wanted, traits, widths))
    }
}
