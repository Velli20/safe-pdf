//! How close a font is to the one that is wanted.

use crate::font_traits::FontTraits;

/// Widths that differ by no more than this are the same, in thousandths of an em on average.
const SAME_WIDTHS: u16 = 3;
/// The largest difference for a font that is known to have the same widths. Names can be wrong.
const LARGEST_DIFFERENCE: u16 = 20;

/// How a font relates to the one that is wanted, from the closest on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[cfg_attr(
    feature = "serde",
    derive(serde::Serialize),
    serde(rename_all = "snake_case")
)]
pub enum FontMatch {
    /// It is of the same family, and neither narrower nor much heavier than others of it.
    SameFamily,
    /// Its family is made to replace that of the other without moving text, as Liberation Sans is
    /// for Arial.
    MetricCompatible,
    /// Nothing is known about the families, but characters have the same widths.
    SameWidths,
    /// Both have serifs, or both have none, or both have characters of one width.
    SameKind,
    /// It looks different.
    Different,
}

/// How close a font is to the one that is wanted. The smaller of two belongs to the closer font.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Closeness {
    /// How many of being bold and being slanted differ. Text that should stand out comes first.
    emphasis: u8,
    /// How the fonts relate.
    pub family: FontMatch,
    /// How much the widths of characters differ on average, in thousandths of an em. The largest
    /// number when they are not known.
    widths: u16,
    /// How many steps the widths within the families are apart.
    stretch: u8,
    /// The difference in weight.
    weight: u16,
}

impl Closeness {
    /// How close `offered` is to `wanted`. `widths` is how much the widths of characters differ on
    /// average, in thousandths of an em, if that is known.
    #[must_use]
    pub fn new(wanted: &FontTraits, offered: &FontTraits, widths: Option<u16>) -> Self {
        let differs_in_weight = wanted.is_bold() != offered.is_bold();
        let differs_in_slant = wanted.is_italic != offered.is_italic;
        Self {
            emphasis: u8::from(differs_in_weight).saturating_add(differs_in_slant.into()),
            family: FontMatch::new(wanted, offered, widths),
            widths: widths.unwrap_or(u16::MAX),
            stretch: wanted.stretch.distance(offered.stretch),
            weight: wanted.weight.abs_diff(offered.weight),
        }
    }

    /// Whether a font the host offers should be used instead of the standard font this library
    /// would use, which is this close. It may neither lose emphasis nor look less related.
    #[must_use]
    pub fn is_better_than(&self, standard: &Self) -> bool {
        if self.emphasis > standard.emphasis || self.family > standard.family {
            return false;
        }
        // The host is likely to offer fonts for the families it expects.
        self < standard || (self == standard && self.family <= FontMatch::MetricCompatible)
    }

    /// Whether the font is bold if that is wanted, and slanted if that is, and otherwise not.
    #[must_use]
    pub fn keeps_emphasis(&self) -> bool {
        self.emphasis == 0
    }
}

impl FontMatch {
    /// How `offered` relates to `wanted`, whose characters differ by `widths` on average.
    fn new(wanted: &FontTraits, offered: &FontTraits, widths: Option<u16>) -> Self {
        let may_be_same =
            wanted.has_proportions_of(offered) && widths.unwrap_or_default() <= LARGEST_DIFFERENCE;
        if may_be_same && !wanted.family.is_empty() && wanted.family == offered.family {
            return Self::SameFamily;
        }
        if may_be_same && wanted.metrics.is_some() && wanted.metrics == offered.metrics {
            return Self::MetricCompatible;
        }
        if wanted.kind != offered.kind {
            return Self::Different;
        }
        if widths.is_some_and(|widths| widths <= SAME_WIDTHS) {
            return Self::SameWidths;
        }
        Self::SameKind
    }
}
