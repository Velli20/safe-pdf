//! Loaded PDF font handles.

use std::sync::{Arc, OnceLock};

use crate::font::{FontFace, FontSource, LineMetrics};
use crate::font_match::FontMatch;
use crate::font_traits::FontTraits;
use crate::pdf_font_spec::PdfFontSpec;

/// A font that is drawn instead of the one a document asks for.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
pub struct SubstituteFont {
    /// Its name, or that of the standard font it looks like for a bundled one.
    #[cfg_attr(feature = "serde", serde(rename = "font"))]
    pub name: String,
    /// How close it is to the font the document asks for.
    pub closeness: FontMatch,
    /// Whether it is bundled with this library, instead of supplied by the host.
    pub is_bundled: bool,
}

impl SubstituteFont {
    /// The name of a font that does not state any.
    pub const UNNAMED: &str = "Unnamed";

    /// One that nothing is known about.
    #[must_use]
    pub fn unknown() -> Self {
        Self {
            name: Self::UNNAMED.to_owned(),
            closeness: FontMatch::Different,
            is_bundled: false,
        }
    }
}

/// Loaded PDF resource retaining both PDF semantics and the selected primary face.
#[derive(Clone)]
pub struct PdfFontHandle {
    /// Shared normalized PDF semantics retained for layout and Type 3 rendering.
    spec: Arc<PdfFontSpec>,
    /// Loaded embedded face or selected whole-font substitute.
    primary: Arc<dyn FontFace>,
    /// The program `primary` was loaded from: the embedded program, or the substitute's.
    source: FontSource,
    /// What the primary face is when it is not that of the document. Selectors must then be
    /// interpreted in its unrelated glyph space.
    substitute: Option<Arc<SubstituteFont>>,
    /// What the document says about the look of the font, once it was needed.
    traits: OnceLock<FontTraits>,
}

impl PdfFontHandle {
    /// Creates a handle from a normalized resource and its selected primary face.
    ///
    /// The face is assumed to represent the font program named by `spec`, so explicit glyph IDs,
    /// names, and CIDs remain valid selectors.
    #[must_use]
    pub fn new(spec: Arc<PdfFontSpec>, primary: Arc<dyn FontFace>, source: FontSource) -> Self {
        Self {
            spec,
            primary,
            source,
            substitute: None,
            traits: OnceLock::new(),
        }
    }

    /// Creates a handle whose selected face is a whole-font substitute, described by `substitute`.
    ///
    /// Layout records this distinction because PDF glyph identifiers do not address an unrelated
    /// substitute face; Unicode lookup must take precedence for that face.
    #[must_use]
    pub fn new_with_substitute(
        spec: Arc<PdfFontSpec>,
        primary: Arc<dyn FontFace>,
        source: FontSource,
        substitute: SubstituteFont,
    ) -> Self {
        Self {
            spec,
            primary,
            source,
            substitute: Some(Arc::new(substitute)),
            traits: OnceLock::new(),
        }
    }

    /// Returns the normalized PDF resource.
    #[must_use]
    pub fn spec(&self) -> &PdfFontSpec {
        self.spec.as_ref()
    }

    /// Returns the primary loaded face selected for the resource.
    ///
    /// Returning the shared handle by reference lets hot-path resolution borrow the face without an
    /// `Arc` increment for every glyph.
    #[must_use]
    pub fn primary(&self) -> &Arc<dyn FontFace> {
        &self.primary
    }

    /// Returns the shared PDF font specification.
    #[must_use]
    pub fn shared_spec(&self) -> &Arc<PdfFontSpec> {
        &self.spec
    }

    /// Returns the program the primary face was loaded from.
    #[must_use]
    pub fn source(&self) -> &FontSource {
        &self.source
    }

    /// The line extent form text set in this font is laid out with: the descriptor's
    /// `/Ascent` and `/Descent`, else the primary face's ascender and descender, else a
    /// default extent.
    #[must_use]
    pub fn line_metrics(&self) -> LineMetrics {
        if let Some(declared) = self.spec.declared_line_metrics() {
            return declared;
        }
        self.primary
            .metrics()
            .and_then(|metrics| metrics.line)
            .unwrap_or(LineMetrics::FALLBACK)
    }

    /// Returns whether the selected face substitutes for an unusable PDF font program.
    #[must_use]
    pub const fn uses_substitute(&self) -> bool {
        self.substitute.is_some()
    }

    /// The font that is drawn instead when the program of the document is missing or unusable.
    #[must_use]
    pub fn substitute(&self) -> Option<&SubstituteFont> {
        self.substitute.as_deref()
    }

    /// What the document says about the look of the font.
    #[must_use]
    pub fn traits(&self) -> &FontTraits {
        self.traits.get_or_init(|| self.spec.traits())
    }
}
