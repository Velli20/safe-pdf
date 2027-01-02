//! Fonts that are offered for text that the fonts of a document cannot draw.

use std::{
    cmp::Ordering,
    sync::{Arc, PoisonError, RwLock},
};

use pdf_font::{CjkCollection, Closeness, FontMatch, FontSource, FontTraits};

use crate::loaded_font::LoadedFont;

/// The CJK collections that fonts are made for.
const COLLECTIONS: [CjkCollection; 4] = [
    CjkCollection::Japan1,
    CjkCollection::Gb1,
    CjkCollection::Cns1,
    CjkCollection::Korea1,
];

/// A font that draws characters other fonts lack, and stands in for those that are not embedded.
pub(crate) struct OfferedFont {
    /// The font.
    pub(crate) font: Arc<LoadedFont>,
    /// The collections it states to be made for.
    declared: Vec<CjkCollection>,
    /// The other collections it has common characters of.
    covered: Vec<CjkCollection>,
    /// Whether it has all letters of Western text.
    has_letters: bool,
}

/// How well a font suits a CJK collection, from the best on.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum CollectionSupport {
    /// It is made for it.
    Declared,
    /// It has its characters.
    Covered,
    /// It has not.
    Missing,
}

impl OfferedFont {
    /// Finds out what `font` can be used for.
    fn new(font: LoadedFont) -> Self {
        let face = font.face.as_ref();
        let supported = COLLECTIONS
            .into_iter()
            .filter(|cjk| cjk.is_covered_by(face));
        let (declared, covered) = supported.partition(|cjk| cjk.is_declared_by(&font.source));
        let mut letters = ('A'..='Z').chain('a'..='z');
        Self {
            declared,
            covered,
            has_letters: letters.all(|letter| face.glyph_for_char(letter).is_some()),
            font: Arc::new(font),
        }
    }

    /// How well it suits `collection`.
    pub(crate) fn support_of(&self, collection: CjkCollection) -> CollectionSupport {
        if self.declared.contains(&collection) {
            CollectionSupport::Declared
        } else if self.covered.contains(&collection) {
            CollectionSupport::Covered
        } else {
            CollectionSupport::Missing
        }
    }

    /// Whether it can be drawn for all Western text in a font like `wanted`. The Latin letters of
    /// CJK fonts and of those bundled for other scripts are only used for the same family.
    fn suits_letters_of(&self, wanted: &FontTraits) -> bool {
        if !self.has_letters {
            return false;
        }
        if self.declared.is_empty() && !self.font.is_bundled {
            return true;
        }
        let closeness = self.font.closeness_to(wanted, None);
        closeness.is_some_and(|found| found.family <= FontMatch::MetricCompatible)
    }

    /// How close it is to `wanted`, without comparing widths.
    fn closeness_rank(&self, wanted: &FontTraits) -> ClosenessRank {
        self.font.closeness_to(wanted, None).into()
    }

    /// Orders fonts that are equally close to what is wanted, by what they are and not by when
    /// they were added. Those of the host come before bundled ones.
    fn order(&self, other: &Self) -> Ordering {
        let (own, others) = (&self.font, &other.font);
        let name = |font: &LoadedFont| font.traits.as_ref().map(|traits| traits.name.clone());
        own.is_bundled
            .cmp(&others.is_bundled)
            .then_with(|| name(own).cmp(&name(others)))
            .then_with(|| own.source.program_order(&others.source))
    }
}

/// The closeness of a font whose look can be unknown, which then comes last.
#[derive(PartialEq, Eq, PartialOrd, Ord)]
enum ClosenessRank {
    /// The look is known.
    Known(Closeness),
    /// It is not.
    Unknown,
}

impl From<Option<Closeness>> for ClosenessRank {
    fn from(closeness: Option<Closeness>) -> Self {
        closeness.map_or(Self::Unknown, Self::Known)
    }
}

/// Order of the files of fonts.
trait ProgramOrder {
    /// Orders two programs by their content.
    fn program_order(&self, other: &Self) -> Ordering;
}

impl ProgramOrder for FontSource {
    fn program_order(&self, other: &Self) -> Ordering {
        let (
            Self::Memory {
                data, face_index, ..
            },
            Self::Memory {
                data: others,
                face_index: index,
                ..
            },
        ) = (self, other)
        else {
            return Ordering::Equal;
        };
        // The newer of two versions tends to be the larger one.
        let by_size = others.len().cmp(&data.len());
        by_size
            .then_with(|| face_index.cmp(index))
            .then_with(|| data.cmp(others))
    }
}

/// The offered fonts of a font system, in the order of [`OfferedFont::order`].
#[derive(Default)]
pub(crate) struct OfferedFonts {
    /// The fonts. Each change leaves a valid list, so a poisoned one is still valid.
    fonts: RwLock<Vec<Arc<OfferedFont>>>,
}

impl OfferedFonts {
    /// Adds `font`. One that is there already becomes one of the host if `font` is.
    pub(crate) fn add(&self, font: LoadedFont) {
        let font = OfferedFont::new(font);
        let mut fonts = self.fonts.write().unwrap_or_else(PoisonError::into_inner);
        let known = fonts
            .iter()
            .position(|known| known.font.source.is_same_file(&font.font.source));
        if let Some(index) = known {
            let is_bundled = fonts.get(index).is_some_and(|known| known.font.is_bundled);
            if font.font.is_bundled || !is_bundled {
                return;
            }
            fonts.remove(index);
        }
        let index = fonts.partition_point(|other| other.order(&font).is_lt());
        fonts.insert(index, Arc::new(font));
    }

    /// The fonts that `is_wanted` accepts.
    pub(crate) fn list(
        &self,
        mut is_wanted: impl FnMut(&OfferedFont) -> bool,
    ) -> Vec<Arc<OfferedFont>> {
        let fonts = self.fonts.read().unwrap_or_else(PoisonError::into_inner);
        let wanted = fonts.iter().filter(|font| is_wanted(font));
        wanted.cloned().collect()
    }

    /// The fonts that can draw all Western text in a font like `wanted`.
    pub(crate) fn with_letters_for(&self, wanted: &FontTraits) -> Vec<Arc<OfferedFont>> {
        self.list(|font| font.suits_letters_of(wanted))
    }

    /// The fonts for a font like `wanted` of `collection`, from the closest on. Those made for the
    /// collection come before those that only have its characters, and then the others.
    pub(crate) fn for_collection(
        &self,
        collection: CjkCollection,
        wanted: &FontTraits,
    ) -> Vec<Arc<OfferedFont>> {
        let mut fonts = self.list(|_| true);
        // This keeps the order of equally close ones.
        fonts.sort_by_key(|offered| {
            (
                offered.support_of(collection),
                offered.closeness_rank(wanted),
            )
        });
        fonts
    }

    /// All fonts, from the closest to `wanted` on.
    pub(crate) fn by_closeness(&self, wanted: &FontTraits) -> Vec<Arc<OfferedFont>> {
        let mut fonts = self.list(|_| true);
        fonts.sort_by_key(|offered| offered.closeness_rank(wanted));
        fonts
    }
}
