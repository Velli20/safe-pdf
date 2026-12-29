//! Fonts for scripts that the Standard 14 fonts lack.

use std::sync::{PoisonError, RwLock};

use pdf_font::{CjkCollection, FallbackCandidate, FontFace, FontSource};

/// A font that draws characters other fonts lack, and stands in for CJK fonts that are not
/// embedded.
struct ScriptFont {
    /// The font file.
    source: FontSource,
    /// The collections whose fonts it can stand in for.
    collections: Vec<CjkCollection>,
}

/// The script fonts of a font system, in the order they are tried.
#[derive(Default)]
pub(crate) struct ScriptFonts {
    /// The fonts. Each is added in one step, so a poisoned list is still valid.
    fonts: RwLock<Vec<ScriptFont>>,
}

impl ScriptFonts {
    /// Adds the font `source`, which `face` was loaded from, before the others.
    pub(crate) fn add(&self, source: FontSource, face: &dyn FontFace) {
        let all = [
            CjkCollection::Japan1,
            CjkCollection::Gb1,
            CjkCollection::Cns1,
            CjkCollection::Korea1,
        ];
        let collections = all.into_iter().filter(|cjk| cjk.is_covered_by(face));
        let font = ScriptFont {
            source,
            collections: collections.collect(),
        };
        let mut fonts = self.fonts.write().unwrap_or_else(PoisonError::into_inner);
        fonts.insert(0, font);
    }

    /// The fonts that can stand in for one of `collection`.
    pub(crate) fn for_collection(&self, collection: CjkCollection) -> Vec<FallbackCandidate> {
        self.candidates(|font| font.collections.contains(&collection))
    }

    /// All fonts.
    pub(crate) fn all(&self) -> Vec<FallbackCandidate> {
        self.candidates(|_| true)
    }

    /// The fonts that `is_wanted` accepts.
    fn candidates(&self, is_wanted: impl Fn(&ScriptFont) -> bool) -> Vec<FallbackCandidate> {
        let fonts = self.fonts.read().unwrap_or_else(PoisonError::into_inner);
        let wanted = fonts.iter().filter(|font| is_wanted(font));
        wanted
            .map(|font| FallbackCandidate {
                source: font.source.clone(),
            })
            .collect()
    }
}
