//! Font program, face, registry, and glyph geometry abstractions.

use std::collections::BTreeMap;
use std::num::NonZeroU16;
use std::sync::Arc;

use bytes::Bytes;
use pdf_graphics::pdf_path::PdfPath;
use pdf_object_reader::inline_bytes::InlineBytes;

use crate::error::FontError;
pub use crate::font_registry::FontRegistry;

/// Stable identity assigned to one loaded font face.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct FontFaceId(pub u64);

/// Font-specific identifier for one glyph.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct GlyphId(pub u32);

impl TryFrom<usize> for GlyphId {
    type Error = std::num::TryFromIntError;

    /// Converts an index to a glyph ID, failing when it does not fit `u32`.
    fn try_from(value: usize) -> Result<Self, Self::Error> {
        u32::try_from(value).map(Self)
    }
}

/// Opaque key understood by an application-provided external font source.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ExternalFontKey(pub Arc<str>);

/// Supported physical font program representations.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FontProgramFormat {
    /// A classic PostScript Type 1 program.
    Type1,
    /// A name-keyed Compact Font Format program, including PDF `/Type1C` data.
    Cff,
    /// A CID-keyed Compact Font Format program, including PDF `/CIDFontType0C` data.
    ///
    /// The label follows the PDF stream subtype, so the program may still turn out to be
    /// name-keyed; the CFF driver loads such a program instead of the Type 0 driver.
    CidCff,
    /// A standalone TrueType program.
    TrueType,
    /// An OpenType container with TrueType outlines.
    OpenTypeTrueType,
    /// An OpenType container with CFF or CFF2 outlines.
    ///
    /// A CID-keyed CFF table addresses its glyphs by CID through the CFF charset.
    OpenTypeCff,
    /// An OpenType container with CFF or CFF2 outlines whose glyphs are addressed by glyph index.
    ///
    /// PDF `/FontFile2` data addresses glyphs by glyph index, so an OpenType/CFF program embedded
    /// there is indexed by physical glyph ID even when its CFF table is CID-keyed.
    GlyphIndexedOpenTypeCff,
    /// A PDF Type 3 program whose glyphs are content streams rather than font bytes.
    Type3,
}

impl FontProgramFormat {
    /// Whether the program carries a built-in encoding that maps codes to glyph names, which
    /// an encoding dictionary without `/BaseEncoding` differs from.
    ///
    /// A [`CidCff`](Self::CidCff) program is excluded by its declared format even though it may
    /// turn out to be name-keyed when loaded.
    pub(crate) fn has_built_in_encoding(self) -> bool {
        matches!(self, Self::Type1 | Self::Cff)
    }
}

/// The `sfnt` version tag of an OpenType container with CFF outlines.
pub(crate) const OPEN_TYPE_CFF_SIGNATURE: &[u8] = b"OTTO";
/// The tag that a collection of OpenType or TrueType fonts starts with.
const COLLECTION_SIGNATURE: &[u8] = b"ttcf";

/// The `sfnt` version tag of the face at `face_index` of the font file or collection `data`.
fn face_signature(data: &[u8], face_index: u32) -> Option<&[u8]> {
    /// The tag, version and number of faces, which the offsets of the faces follow.
    const COLLECTION_HEADER_LENGTH: usize = 12;
    if !data.starts_with(COLLECTION_SIGNATURE) {
        return data.first_chunk::<4>().map(<[u8; 4]>::as_slice);
    }
    let entry = usize::try_from(face_index).ok()?.checked_mul(4)?;
    let offsets = data.get(COLLECTION_HEADER_LENGTH..)?;
    let offset = u32::from_be_bytes(*offsets.get(entry..)?.first_chunk()?);
    let face = data.get(usize::try_from(offset).ok()?..)?;
    face.first_chunk::<4>().map(<[u8; 4]>::as_slice)
}

/// Origin and storage for a font program requested by the loader.
#[derive(Debug, Clone)]
pub enum FontSource {
    /// Font bytes embedded in a PDF or supplied directly by the application.
    Memory {
        /// Shared immutable program bytes.
        data: Bytes,
        /// Declared or detected program format.
        format: FontProgramFormat,
        /// Zero-based face index for collection containers.
        face_index: u32,
    },
    /// A font that must be obtained from an application-owned database.
    External {
        /// Provider-specific lookup key.
        key: ExternalFontKey,
        /// Expected program format when it is known.
        format_hint: Option<FontProgramFormat>,
        /// Zero-based face index for collection containers.
        face_index: u32,
    },
    /// A PDF Type 3 face represented by normalized glyph procedure handles.
    Type3 {
        /// Procedure handles indexed by glyph name.
        glyphs: Arc<BTreeMap<GlyphName, GlyphId>>,
    },
}

impl FontSource {
    /// The face at `face_index` of an OpenType or TrueType font file or collection.
    #[must_use]
    pub fn from_file(data: Bytes, face_index: u32) -> Self {
        let format = if face_signature(&data, face_index) == Some(OPEN_TYPE_CFF_SIGNATURE) {
            FontProgramFormat::OpenTypeCff
        } else {
            FontProgramFormat::TrueType
        };
        Self::Memory {
            data,
            format,
            face_index,
        }
    }

    /// Whether this is the same face of the same file as `other`, both held in memory.
    #[must_use]
    pub fn is_same_file(&self, other: &Self) -> bool {
        let Self::Memory {
            data, face_index, ..
        } = self
        else {
            return false;
        };
        matches!(other, Self::Memory { data: other, face_index: index, .. }
            if index == face_index && other == data)
    }

    /// The format of a program held in memory, such as one embedded in the PDF; `None` for
    /// external and Type 3 sources.
    pub(crate) fn embedded_format(&self) -> Option<FontProgramFormat> {
        match self {
            Self::Memory { format, .. } => Some(*format),
            Self::External { .. } | Self::Type3 { .. } => None,
        }
    }
}

impl From<&FontSource> for Option<FontProgramFormat> {
    /// Extracts an explicitly declared format from a font source.
    ///
    /// External sources may intentionally omit a format hint, in which case
    /// the caller must supply the format it is attempting to load. Keeping
    /// that fallback choice in the driver preserves useful diagnostics for
    /// each driver's source-specific error path.
    fn from(source: &FontSource) -> Self {
        match source {
            FontSource::Memory { format, .. }
            | FontSource::External {
                format_hint: Some(format),
                ..
            } => Some(*format),
            FontSource::External {
                format_hint: None, ..
            } => None,
            FontSource::Type3 { .. } => Some(FontProgramFormat::Type3),
        }
    }
}

/// A normalized glyph name without a leading PDF slash.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct GlyphName(pub InlineBytes);

/// Global metrics of a font program.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FontMetrics {
    /// Number of design units per em square.
    pub units_per_em: NonZeroU16,
    /// The program's line extent; `None` when it declares no usable ascender and descender.
    pub line: Option<LineMetrics>,
}

/// The extent of a line of text, in fractions of the font size.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LineMetrics {
    /// Height above the baseline.
    pub ascent: f32,
    /// Depth below the baseline, as a negative value.
    pub descent: f32,
}

impl LineMetrics {
    /// The extent of a face without usable metrics.
    ///
    /// This is the conventional 80/20 division of an em-square line box: 80% above the
    /// baseline and 20% below it. It is not prescribed by the PDF or OpenType
    /// specifications.
    pub const FALLBACK: Self = Self {
        ascent: 0.8,
        descent: -0.2,
    };

    /// The extent between `ascender` and `descender`, in the design units of a program
    /// with `units_per_em`; `None` unless both are finite and the ascender lies above the
    /// descender.
    #[must_use]
    pub fn from_design_units(
        ascender: f32,
        descender: f32,
        units_per_em: NonZeroU16,
    ) -> Option<Self> {
        let units = f32::from(units_per_em.get());
        let line = Self {
            ascent: ascender / units,
            descent: descender / units,
        };
        (line.ascent.is_finite() && line.descent.is_finite() && line.ascent > line.descent)
            .then_some(line)
    }

    /// The distance between the baselines of consecutive lines.
    #[must_use]
    pub fn line_height(&self) -> f32 {
        self.ascent - self.descent
    }
}

/// Renderable geometry supplied by a loaded font face.
#[derive(Clone)]
pub enum GlyphGeometry {
    /// A scalable vector outline in font design units.
    Outline(PdfPath),
    /// A PDF Type 3 character procedure delegated to the integration backend.
    Type3(GlyphId),
}

/// Parameters passed to a format driver while loading a font face.
#[derive(Debug, Clone)]
pub struct FontLoadRequest {
    /// Program source to load.
    pub source: FontSource,
    /// Registry-allocated identity for the face being loaded.
    pub face_id: FontFaceId,
}

/// A parsed, immutable font face usable by PDF layout and rendering workers.
pub trait FontFace: Send + Sync {
    /// Returns the stable identity assigned to this face.
    fn id(&self) -> FontFaceId;

    /// Returns global design-space metrics when the font provides them.
    fn metrics(&self) -> Option<FontMetrics>;

    /// Resolves a Unicode scalar to a glyph identifier when the face covers it.
    fn glyph_for_char(&self, character: char) -> Option<GlyphId>;

    /// Resolves a PostScript glyph name when supported by the face.
    fn glyph_for_name(&self, name: &GlyphName) -> Option<GlyphId>;

    /// Resolves a one-byte simple-font character code through the face's code-keyed cmap
    /// subtables, as symbolic TrueType fonts require, or through a Type 1 or CFF program's
    /// built-in encoding.
    ///
    /// Faces without such a mapping return `None`. A built-in encoding is authoritative, so a
    /// code it leaves unassigned resolves to `.notdef`.
    fn glyph_for_code(&self, _code: u8) -> Option<GlyphId> {
        None
    }

    /// Returns the form of `glyph` the face draws in upright vertical writing, when it has a
    /// separate one: its `vert` substitution, which rotates or repositions punctuation, small
    /// kana and similar glyphs for vertical lines.
    fn vertical_glyph(&self, _glyph: GlyphId) -> Option<GlyphId> {
        None
    }

    /// Returns the glyph's horizontal advance in font design units when available.
    ///
    /// A glyph the face does not contain has no advance: `Ok(None)`, not an error. Errors
    /// report a program that cannot be evaluated.
    ///
    /// PDF layout uses this only when an unrelated fallback face supplies the glyph. Native PDF
    /// faces continue to use widths from the PDF font dictionary.
    fn horizontal_advance(&self, glyph: GlyphId) -> Result<Option<f32>, FontError>;

    /// Returns renderable geometry for one glyph, in font design units.
    fn glyph_geometry(&self, glyph: GlyphId) -> Result<Option<GlyphGeometry>, FontError>;
}

/// Format-specific loader that turns font sources into immutable faces.
pub trait FontDriver: Send + Sync {
    /// Reports whether this driver accepts the supplied program format.
    fn supports(&self, format: FontProgramFormat) -> bool;

    /// Loads one face from a normalized request.
    fn load(&self, request: &FontLoadRequest) -> Result<Arc<dyn FontFace>, FontError>;
}
