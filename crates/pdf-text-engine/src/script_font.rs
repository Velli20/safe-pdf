//! Fonts for scripts that the Standard 14 fonts lack.

use std::sync::{PoisonError, RwLock};

use pdf_font::{CjkCollection, FallbackCandidate, FontFace, FontSource};

/// A font that draws characters other fonts lack, and stands in for CJK fonts that are not
/// embedded.
struct ScriptFont {
    /// The font file.
    source: FontSource,
    /// The collections it states to be made for.
    declared: Vec<CjkCollection>,
    /// The other collections it has common characters of.
    covered: Vec<CjkCollection>,
}

/// The script fonts of a font system, in the order they are tried.
#[derive(Default)]
pub(crate) struct ScriptFonts {
    /// The fonts. Each change leaves a valid list, so a poisoned one is still valid.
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
        let supported = all.into_iter().filter(|cjk| cjk.is_covered_by(face));
        let (declared, covered) = supported.partition(|cjk| cjk.is_declared_by(&source));
        let font = ScriptFont {
            source,
            declared,
            covered,
        };
        let mut fonts = self.fonts.write().unwrap_or_else(PoisonError::into_inner);
        fonts.insert(0, font);
    }

    /// Moves the font `source` before the others, and returns whether it was added before.
    pub(crate) fn promote(&self, source: &FontSource) -> bool {
        let mut fonts = self.fonts.write().unwrap_or_else(PoisonError::into_inner);
        let known = fonts
            .iter()
            .position(|font| font.source.is_same_file(source));
        let Some(index) = known else {
            return false;
        };
        let font = fonts.remove(index);
        fonts.insert(0, font);
        true
    }

    /// The fonts that can stand in for one of `collection`: those made for it, and then those
    /// that only have its characters.
    pub(crate) fn for_collection(&self, collection: CjkCollection) -> Vec<FallbackCandidate> {
        let mut candidates = self.candidates(|font| font.declared.contains(&collection));
        candidates.extend(self.candidates(|font| font.covered.contains(&collection)));
        candidates
    }

    /// All fonts, starting with those that can stand in for one of `collection`.
    pub(crate) fn all_for(&self, collection: CjkCollection) -> Vec<FallbackCandidate> {
        let mut candidates = self.for_collection(collection);
        candidates.extend(self.candidates(|font| {
            !font.declared.contains(&collection) && !font.covered.contains(&collection)
        }));
        candidates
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
