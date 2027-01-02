//! What is known about a font that another one is looked for.

use std::{cell::OnceCell, sync::Arc};

use pdf_font::{
    CjkCollection, Closeness, FontTraits, FontWeight, PdfFontSpec, Standard14Font, SubstituteFont,
    pdf_font_handle::PdfFontHandle,
};

use crate::{declared_widths::DeclaredWidths, loaded_font::LoadedFont, offered_fonts::OfferedFont};

/// A font that [`FontSystem::closer_fonts_for`](crate::FontSystem::closer_fonts_for) and
/// [`FontSystem::fallback_fonts_for`](crate::FontSystem::fallback_fonts_for) find similar ones for.
#[derive(Clone)]
pub struct WantedFont<'a> {
    /// Its look.
    pub(crate) traits: FontTraits,
    /// The font of the document that states the widths of its characters, if there is one.
    measured: Option<&'a PdfFontSpec>,
    /// The widths that `measured` states, once they were needed: reading them takes a while.
    widths: OnceCell<Option<DeclaredWidths>>,
    /// The collection its characters are from, if it is a CJK font.
    pub(crate) collection: Option<CjkCollection>,
    /// The standard font that is used when nothing closer is offered; `None` for symbols, which
    /// only look right in that font.
    pub(crate) standard: Option<Standard14Font>,
    /// Whether fonts that are not bold when this is, or the other way around, are of no use.
    needs_weight: bool,
}

impl<'a> WantedFont<'a> {
    /// One like the font `spec` of a document.
    #[must_use]
    pub fn like(spec: &'a PdfFontSpec) -> Self {
        Self {
            measured: Some(spec),
            ..Self::with_look(spec, spec.traits())
        }
    }

    /// One that looks like the loaded font `font`, without comparing widths of characters.
    pub(crate) fn looking_like(font: &'a PdfFontHandle) -> Self {
        Self::with_look(font.spec(), font.traits().clone())
    }

    /// One for the same characters as `spec` that looks as `traits` say.
    fn with_look(spec: &PdfFontSpec, traits: FontTraits) -> Self {
        let standard = spec.substitute_standard14();
        Self {
            traits,
            measured: None,
            widths: OnceCell::new(),
            collection: spec.cjk_collection(),
            standard: standard.has_letters().then_some(standard),
            needs_weight: false,
        }
    }

    /// Its look.
    #[must_use]
    pub fn traits(&self) -> &FontTraits {
        &self.traits
    }

    /// The same font in `weight`. Only fonts that are bold, or not bold, as well are of use.
    #[must_use]
    pub fn in_weight(self, weight: FontWeight) -> Self {
        let is_italic = self.traits.is_italic();
        Self {
            traits: self.traits.in_weight(weight),
            // It states those of the other weight.
            measured: None,
            widths: OnceCell::new(),
            standard: self.standard.map(|font| font.in_style(weight, is_italic)),
            needs_weight: true,
            ..self
        }
    }

    /// Whether `font` has the weight that this needs, if it needs one.
    pub(crate) fn accepts(&self, font: &LoadedFont) -> bool {
        let traits = font.traits.as_ref();
        !self.needs_weight || traits.is_some_and(|traits| traits.is_bold() == self.traits.is_bold())
    }

    /// Describes `font` as a substitute for this one.
    pub(crate) fn describe(&self, font: &LoadedFont) -> SubstituteFont {
        font.as_substitute(&self.traits, self.difference_from(font))
    }

    /// The `fonts` that should be used instead of `standard`, from the closest on.
    pub(crate) fn closer_than(
        &self,
        standard: &LoadedFont,
        fonts: Vec<Arc<OfferedFont>>,
    ) -> Vec<Arc<OfferedFont>> {
        // Without any, the widths are not needed.
        if fonts.is_empty() {
            return fonts;
        }
        let Some(standard) = self.closeness_of(standard) else {
            return Vec::new();
        };
        let ranked = fonts.into_iter().filter_map(|offered| {
            let closeness = self.closeness_of(&offered.font)?;
            Some(RankedFont { offered, closeness })
        });
        let mut closer: Vec<_> = ranked
            .filter(|font| font.closeness.is_better_than(&standard))
            .collect();
        closer.sort_by_key(|font| font.closeness);
        closer.into_iter().map(|font| font.offered).collect()
    }

    /// How close `font` is, if its look is known.
    fn closeness_of(&self, font: &LoadedFont) -> Option<Closeness> {
        font.closeness_to(&self.traits, self.difference_from(font))
    }

    /// How much the widths of characters in `font` differ on average, if that is known.
    fn difference_from(&self, font: &LoadedFont) -> Option<u16> {
        let measured = self.measured?;
        let widths = self
            .widths
            .get_or_init(|| DeclaredWidths::of(measured).ok());
        widths.as_ref()?.difference_from(font.face.as_ref())
    }
}

/// A font with how close it is to the one that is wanted.
struct RankedFont {
    /// The font.
    offered: Arc<OfferedFont>,
    /// How close it is.
    closeness: Closeness,
}
