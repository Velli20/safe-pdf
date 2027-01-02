//! Normalized PDF font resources, encodings, CMaps, and metrics.

use std::collections::BTreeMap;
use std::sync::Arc;

use crate::flags::FontFlags;
use crate::font::{GlyphName, LineMetrics};
use crate::font_traits::FontStretch;
use crate::glyph_widths_map::GlyphWidthsMap;
pub use crate::pdf_font_spec::PdfFontSpec;
pub use crate::simple_font_spec::SimpleFontSpec;
pub use crate::standard14::Standard14Font;
pub use crate::type0_font_spec::{
    CidFontKind, CidFontSpec, CidToGidMap, CidToUnicode, Type0FontSpec,
};
pub use crate::type3_font_spec::{CharProcedures, Type3FontSpec};
pub use pdf_cmap::{PdfCode, ToUnicodeMap};

/// Number of PDF glyph-space units in one text-space em.
///
/// Except for Type 3 fonts, PDF glyph widths and text-positioning adjustments use
/// thousandths of text space. This value is also the conventional units-per-em
/// fallback for font programs whose physical metrics are missing or unusable.
pub const PDF_GLYPH_SPACE_UNITS_PER_EM: f32 = 1_000.0;

/// Advance assumed for a simple-font glyph when the font has neither `/Widths` nor a
/// descriptor `/MissingWidth`.
///
/// The specification's `/MissingWidth` default of zero would stack such glyphs on one
/// origin. Half an em approximates an average Latin glyph advance, so text whose widths
/// are absent (notably unembedded Standard 14 fonts) keeps readable spacing.
pub(crate) const FALLBACK_GLYPH_WIDTH: f32 = PDF_GLYPH_SPACE_UNITS_PER_EM / 2.0;

/// A simple font's resolved one-byte encoding.
#[derive(Debug, Clone)]
pub struct SimpleEncoding {
    /// Glyph names indexed by one-byte character code: the base encoding with its
    /// differences applied. A code without a name defers to the font program.
    pub names: BTreeMap<u8, GlyphName>,
}

/// A glyph's width in PDF glyph space, and whether the PDF states it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum GlyphWidth {
    /// Stated by the font dictionary: a width-table entry, or the `/MissingWidth` covering
    /// the codes a `/Widths` table omits. Authoritative whichever face draws the glyph.
    Declared(f32),
    /// Assumed for a glyph the font lists no width for. The advance of a substitute face
    /// takes precedence over it.
    Assumed(f32),
}

/// Sparse PDF metrics table with a required default.
///
/// Each font decoder builds it from the font dictionary's width table and the default
/// width its kind declares.
#[derive(Debug, Clone)]
pub struct PdfMetrics {
    /// Width used when no explicit entry exists.
    pub default: GlyphWidth,
    /// Explicit widths indexed by character code or CID.
    pub explicit: GlyphWidthsMap,
}

/// Descriptor information shared by PDF font subtypes.
#[derive(Debug, Clone, Default)]
pub struct PdfFontDescriptor {
    /// The descriptor's `/Flags`; empty when absent or malformed.
    pub flags: FontFlags,
    /// Missing width in PDF glyph-space units.
    pub missing_width: Option<f32>,
    /// The line extent `/Ascent` and `/Descent` declare; `None` when the descriptor
    /// declares neither, or both as zero.
    pub line: Option<LineMetrics>,
    /// The `/FontWeight`, from 100 for the thinnest to 900; `None` when absent or malformed.
    pub weight: Option<u16>,
    /// The `/FontStretch`, as the class that font files state their width as.
    pub stretch: Option<FontStretch>,
}

/// Registry and ordering information from a CID font dictionary.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CidSystemInfo {
    /// Registry string.
    pub registry: Arc<[u8]>,
    /// Ordering string.
    pub ordering: Arc<[u8]>,
    /// Supplement number.
    pub supplement: u32,
}
