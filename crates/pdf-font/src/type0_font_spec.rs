//! Composite Type 0 specifications and their CID descendant fonts.

use crate::{
    PDF_GLYPH_SPACE_UNITS_PER_EM,
    calibri_glyph_order::unicode_for_glyph,
    cid_vertical_metrics::CidVerticalMetrics,
    core_font_glyph_order::CoreFontGlyphOrder,
    error::FontError,
    font::{FontSource, GlyphId},
    pdf::{CidSystemInfo, GlyphWidth, PdfFontDescriptor, PdfMetrics, ToUnicodeMap},
    pdf_font_program::{CidType0Program, FontDescriptorEntry, TrueTypeProgram},
    standard14::{Standard14Font, from_base_font_name},
};
use pdf_cmap::{Cid, PdfCMap, Type0EncodingCMap, predefined::PredefinedCidToUnicode};
use pdf_object_reader::pdf_name::PdfName;
use pdf_object_reader::{
    FromPdfObject, ObjectAccess, ObjectContext, ReadResult, object_variant::ObjectVariant,
};
use std::sync::Arc;

/// Descendant subtype used by a Type 0 composite font.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CidFontKind {
    /// CIDFontType0, normally backed by CID-keyed CFF outlines, and sometimes by a classic Type 1
    /// program whose glyph indices CIDs address directly.
    Type0,
    /// CIDFontType2, backed by TrueType outlines.
    Type2,
}

/// Normalized descendant font used by a Type 0 composite font.
#[derive(Clone)]
pub struct CidFontSpec {
    /// Descendant subtype.
    pub kind: CidFontKind,
    /// Parsed descriptor information.
    pub descriptor: PdfFontDescriptor,
    /// Embedded or externally supplied descendant program.
    pub program: Option<FontSource>,
    /// CID collection identity.
    pub system_info: CidSystemInfo,
    /// Horizontal CID widths from `/DW` and `/W`.
    pub metrics: PdfMetrics,
    /// Vertical CID metrics from `/DW2` and `/W2`, used under a vertical encoding CMap.
    pub vertical: CidVerticalMetrics,
    /// CID-to-glyph identifier mapping applied before the descendant's own CID lookup.
    pub cid_to_gid: CidToGidMap,
    /// Best-effort CID-to-Unicode mapping for font substitution.
    pub cid_to_unicode: Option<CidToUnicode>,
}

/// Normalized Type 0 composite font.
#[derive(Clone)]
pub struct Type0FontSpec {
    /// PDF base font name without a leading slash.
    pub base_font: Arc<[u8]>,
    /// Source-code-to-CID encoding CMap.
    pub encoding: Arc<dyn PdfCMap>,
    /// The single descendant CID font.
    pub descendant: CidFontSpec,
    /// Optional source-code-to-Unicode map.
    pub to_unicode: Option<Arc<ToUnicodeMap>>,
}

/// `/CIDToGIDMap` of a CID descendant of either subtype.
#[derive(Clone, Default)]
pub enum CidToGidMap {
    /// `/Identity` or any non-stream value: CIDs are used as glyph identifiers.
    #[default]
    Identity,
    /// Big-endian glyph identifiers indexed by CID.
    Table(Arc<[u16]>),
}

impl CidToGidMap {
    /// Returns the glyph identifier the table assigns to `cid`, or `None` for an identity map
    /// or a CID outside the table.
    pub fn glyph(&self, cid: Cid) -> Option<GlyphId> {
        let Self::Table(table) = self else {
            return None;
        };
        let gid = table.get(usize::try_from(cid.0).ok()?)?;
        Some(GlyphId(u32::from(*gid)))
    }
}

/// Best-effort CID-to-Unicode mapping used when a CID font has no `/ToUnicode` entry.
#[derive(Clone)]
pub struct CidToUnicode(CidToUnicodeSource);

/// Backing table or collection for [`CidToUnicode`].
#[derive(Clone)]
enum CidToUnicodeSource {
    /// Inverted predefined Unicode CMaps of a CJK character collection.
    Collection {
        /// Inverted horizontal Unicode CMap, which answers first.
        horizontal: &'static PredefinedCidToUnicode,
        /// Inverted vertical Unicode CMap, which maps the collection's vertical-form CIDs to
        /// the characters they are the upright forms of.
        vertical: Option<&'static PredefinedCidToUnicode>,
        /// Inverted one-byte ASCII codes of the collection's EUC or Big5 CMap, which map its
        /// half-width Latin CIDs to their characters.
        half_width_ascii: Option<&'static PredefinedCidToUnicode>,
    },
    /// CIDs are glyph indices in the glyph order of a TrueType core font.
    ///
    /// A non-embedded Identity CIDFontType2 font naming Arial, Times New Roman, Courier New, or
    /// Tahoma selects glyphs of that font by index, so its CIDs follow that font's order.
    CoreFont(CoreFontGlyphOrder),
    /// CIDs are glyph indices in Calibri's glyph order.
    ///
    /// A non-embedded Identity CIDFontType2 font naming Calibri selects glyphs of that font by
    /// index. Calibri's order is its own, so only its known indices map to characters.
    CalibriGlyphOrder,
}

impl CidToUnicode {
    /// Wraps a predefined CJK collection's inverted horizontal Unicode map and, when the
    /// collection has them, its inverted vertical map and half-width ASCII map, consulted in
    /// that order only for CIDs the maps before them leave unmapped.
    pub(crate) fn collection(
        horizontal: &'static PredefinedCidToUnicode,
        vertical: Option<&'static PredefinedCidToUnicode>,
        half_width_ascii: Option<&'static PredefinedCidToUnicode>,
    ) -> Self {
        Self(CidToUnicodeSource::Collection {
            horizontal,
            vertical,
            half_width_ascii,
        })
    }

    /// Returns the Unicode value of `cid`, if known.
    #[must_use]
    pub fn get(&self, cid: Cid) -> Option<char> {
        match self.0 {
            CidToUnicodeSource::Collection {
                horizontal,
                vertical,
                half_width_ascii,
            } => horizontal
                .get(cid)
                .or_else(|| vertical.and_then(|map| map.get(cid)))
                .or_else(|| half_width_ascii.and_then(|map| map.get(cid))),
            CidToUnicodeSource::CoreFont(order) => order.unicode(usize::try_from(cid.0).ok()?),
            CidToUnicodeSource::CalibriGlyphOrder => unicode_for_glyph(u16::try_from(cid.0).ok()?),
        }
    }

    /// The known glyph order of the TrueType font `base_font` names: Calibri's or Arial Black's
    /// own order, the standard Macintosh order for Century Gothic, Verdana's or Tahoma's variant
    /// of the order the core fonts share, or that order itself for a core font that keeps it; the
    /// symbol fonts do not.
    fn glyph_order(base_font: &[u8]) -> Option<Self> {
        let unprefixed = base_font
            .rsplit(|byte| *byte == b'+')
            .next()
            .unwrap_or(base_font);
        let family = unprefixed
            .split(|byte| matches!(byte, b',' | b'-' | b' '))
            .next();
        if family == Some(b"Calibri".as_slice())
            || matches!(
                unprefixed,
                b"CalibriBold"
                    | b"CalibriItalic"
                    | b"CalibriBoldItalic"
                    | b"CalibriRegular"
                    | b"CalibriMT"
            )
        {
            return Some(Self(CidToUnicodeSource::CalibriGlyphOrder));
        }
        if family == Some(b"ArialBlack".as_slice()) || unprefixed.starts_with(b"Arial Black") {
            return Some(Self(CidToUnicodeSource::CoreFont(
                CoreFontGlyphOrder::ArialBlack,
            )));
        }
        if family == Some(b"CenturyGothic".as_slice()) || unprefixed.starts_with(b"Century Gothic")
        {
            return Some(Self(CidToUnicodeSource::CoreFont(
                CoreFontGlyphOrder::Macintosh,
            )));
        }
        if family == Some(b"Verdana".as_slice()) {
            return Some(Self(CidToUnicodeSource::CoreFont(
                CoreFontGlyphOrder::Verdana,
            )));
        }
        if family == Some(b"Tahoma".as_slice()) {
            return Some(Self(CidToUnicodeSource::CoreFont(
                CoreFontGlyphOrder::Tahoma,
            )));
        }
        from_base_font_name(base_font)
            .is_some_and(Standard14Font::has_standard_glyph_order)
            .then_some(Self(CidToUnicodeSource::CoreFont(
                CoreFontGlyphOrder::Standard,
            )))
    }
}

impl FromPdfObject for CidToGidMap {
    /// Decodes a stream into its `u16` table, ignoring a trailing odd byte.
    fn from_pdf_object(context: ObjectContext<'_, impl ObjectAccess + ?Sized>) -> ReadResult<Self> {
        let ObjectVariant::Stream(stream) = context.object() else {
            return Ok(Self::Identity);
        };
        let (pairs, _) = stream.raw_data().as_chunks::<2>();
        Ok(Self::Table(
            pairs.iter().copied().map(u16::from_be_bytes).collect(),
        ))
    }
}

impl FromPdfObject for CidFontKind {
    /// Decodes the descendant dictionary's Subtype name into a supported CID kind.
    fn from_pdf_object(context: ObjectContext<'_, impl ObjectAccess + ?Sized>) -> ReadResult<Self> {
        let name = context.decode::<PdfName>()?;
        match &*name {
            b"CIDFontType0" => Ok(Self::Type0),
            b"CIDFontType2" => Ok(Self::Type2),
            other => Err(FontError::UnsupportedCidFontSubtype {
                subtype: String::from_utf8_lossy(other).into_owned(),
            }
            .into()),
        }
    }
}

impl FromPdfObject for CidFontSpec {
    /// Parses the descendant within its parent font's traversal.
    fn from_pdf_object(
        mut context: ObjectContext<'_, impl ObjectAccess + ?Sized>,
    ) -> ReadResult<Self> {
        let mut entries = context.entries()?;
        let kind: CidFontKind = entries.required(b"Subtype")?;
        let base_font: Option<PdfName> = entries.lenient(b"BaseFont");
        let FontDescriptorEntry {
            descriptor,
            program,
        } = match kind {
            CidFontKind::Type0 => entries
                .optional::<FontDescriptorEntry<CidType0Program>>(b"FontDescriptor")?
                .map(FontDescriptorEntry::into_source),
            CidFontKind::Type2 => entries
                .optional::<FontDescriptorEntry<TrueTypeProgram>>(b"FontDescriptor")?
                .map(FontDescriptorEntry::into_source),
        }
        .unwrap_or_default();
        let default_width = entries
            .optional::<f32>(b"DW")?
            .unwrap_or(PDF_GLYPH_SPACE_UNITS_PER_EM);
        let system_info = entries
            .optional::<CidSystemInfo>(b"CIDSystemInfo")?
            .unwrap_or_default();
        let cid_to_gid: CidToGidMap = entries.lenient(b"CIDToGIDMap").unwrap_or_default();
        let metrics = PdfMetrics {
            default: GlyphWidth::Assumed(default_width),
            explicit: context.reborrow().decode()?,
        };
        let vertical: CidVerticalMetrics = context.decode()?;
        // A substituted TrueType font without its own glyph map is indexed by CID.
        let indexes_named_font = kind == CidFontKind::Type2
            && program.is_none()
            && matches!(cid_to_gid, CidToGidMap::Identity);
        let cid_to_unicode = system_info.cid_to_unicode_map().or_else(|| {
            base_font
                .as_deref()
                .filter(|_| indexes_named_font)
                .and_then(CidToUnicode::glyph_order)
        });
        Ok(Self {
            kind,
            descriptor,
            program,
            system_info,
            metrics,
            vertical,
            cid_to_gid,
            cid_to_unicode,
        })
    }
}

impl FromPdfObject for Type0FontSpec {
    /// Decodes a Type 0 dictionary without whole-font substitution, requiring exactly one
    /// descendant and defaulting to an Identity-H encoding.
    fn from_pdf_object(context: ObjectContext<'_, impl ObjectAccess + ?Sized>) -> ReadResult<Self> {
        let mut context = context.dictionary()?;
        let [descendant] = context.required::<[CidFontSpec; 1]>(b"DescendantFonts")?;
        let encoding = match context.optional::<Type0EncodingCMap>(b"Encoding")? {
            Some(encoding) => encoding,
            None => Type0EncodingCMap::from_name(b"Identity-H")?,
        };
        Ok(Self {
            base_font: context.lenient(b"BaseFont").unwrap_or_default(),
            encoding: Arc::new(encoding),
            descendant,
            to_unicode: context.lenient(b"ToUnicode").map(Arc::new),
        })
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::panic, clippy::expect_used)]
mod tests {
    use super::CidFontSpec;
    use crate::pdf_font_spec::PdfFontSpec;
    use pdf_cmap::Cid;
    use pdf_object_reader::{
        EmptySource, ObjectReader, dictionary::Dictionary, object_variant::ObjectVariant,
        pdf_string::PdfString, stream::StreamObject, string_kind::StringKind,
    };

    fn name(value: &[u8]) -> ObjectVariant {
        PdfString::from(value, StringKind::Name)
    }

    #[test]
    fn unparsable_to_unicode_keeps_the_type0_font() {
        let descendant = Dictionary::from_entries([
            (b"Subtype".as_slice(), name(b"CIDFontType2")),
            (
                b"W".as_slice(),
                ObjectVariant::Array(
                    vec![
                        ObjectVariant::Integer(70),
                        ObjectVariant::Array(vec![ObjectVariant::Integer(525)].into()),
                    ]
                    .into(),
                ),
            ),
        ]);
        let to_unicode = StreamObject::new(7, 0, Dictionary::default(), b"s\x80)\x1a4I".as_slice());
        let font = Dictionary::from_entries([
            (b"Subtype".as_slice(), name(b"Type0")),
            (b"Encoding".as_slice(), name(b"Identity-H")),
            (
                b"DescendantFonts".as_slice(),
                ObjectVariant::Array(vec![ObjectVariant::Dictionary(descendant)].into()),
            ),
            (b"ToUnicode".as_slice(), ObjectVariant::Stream(to_unicode)),
        ]);

        let spec = ObjectReader::new(EmptySource)
            .read::<PdfFontSpec>(&ObjectVariant::Dictionary(font))
            .expect("the font resource should decode");

        let PdfFontSpec::Type0(spec) = spec else {
            panic!("a malformed /ToUnicode must not replace the Type 0 font");
        };
        assert!(spec.to_unicode.is_none());
        assert_eq!(spec.descendant.metrics.explicit.get(70), Some(525.0));
    }

    #[test]
    fn non_embedded_calibri_maps_cids_through_its_glyph_order() {
        for font_name in [
            b"Calibri".as_slice(),
            b"Calibri,Bold".as_slice(),
            b"Calibri-Italic".as_slice(),
            b"CalibriBold".as_slice(),
            b"ABCDEF+Calibri".as_slice(),
        ] {
            let descendant = Dictionary::from_entries([
                (b"Subtype".as_slice(), name(b"CIDFontType2")),
                (b"BaseFont".as_slice(), name(font_name)),
            ]);
            let spec = ObjectReader::new(EmptySource)
                .read::<CidFontSpec>(&ObjectVariant::Dictionary(descendant))
                .expect("the descendant should decode");
            let map = spec
                .cid_to_unicode
                .expect("Calibri has a known glyph order");
            assert_eq!(map.get(Cid(4)), Some('A'));
            assert_eq!(map.get(Cid(258)), Some('a'));
            assert_eq!(map.get(Cid(878)), Some('|'));
            assert_eq!(map.get(Cid(882)), Some('-'));
            assert_eq!(map.get(Cid(1013)), Some('9'));
            assert_eq!(map.get(Cid(1086)), Some('\u{2212}'));
            assert_eq!(map.get(Cid(1)), None);
            assert_eq!(map.get(Cid(2)), None);
        }
    }

    #[test]
    fn non_embedded_arial_unicode_ms_maps_cids_through_the_core_glyph_order() {
        for font_name in [
            b"ArialUnicodeMS".as_slice(),
            b"ArialUnicodeMS,Bold".as_slice(),
        ] {
            let descendant = Dictionary::from_entries([
                (b"Subtype".as_slice(), name(b"CIDFontType2")),
                (b"BaseFont".as_slice(), name(font_name)),
            ]);
            let spec = ObjectReader::new(EmptySource)
                .read::<CidFontSpec>(&ObjectVariant::Dictionary(descendant))
                .expect("the descendant should decode");
            let map = spec
                .cid_to_unicode
                .expect("Arial Unicode MS keeps the core font glyph order");
            assert_eq!(map.get(Cid(36)), Some('A'));
            assert_eq!(map.get(Cid(44)), Some('I'));
            assert_eq!(map.get(Cid(68)), Some('a'));
        }
    }

    #[test]
    fn non_embedded_arial_black_maps_cids_through_the_core_glyph_order() {
        let descendant = Dictionary::from_entries([
            (b"Subtype".as_slice(), name(b"CIDFontType2")),
            (b"BaseFont".as_slice(), name(b"ArialBlack,Bold")),
        ]);
        let spec = ObjectReader::new(EmptySource)
            .read::<CidFontSpec>(&ObjectVariant::Dictionary(descendant))
            .expect("the descendant should decode");
        let map = spec
            .cid_to_unicode
            .expect("Arial Black keeps the core font glyph order");
        assert_eq!(map.get(Cid(51)), Some('P'));
        assert_eq!(map.get(Cid(36)), Some('A'));
        assert_eq!(map.get(Cid(227)), Some('ł'));
        assert_eq!(map.get(Cid(264)), Some('ą'));
        assert_eq!(map.get(Cid(291)), Some('Ś'));
    }

    #[test]
    fn non_embedded_century_gothic_maps_cids_through_the_macintosh_glyph_order() {
        let descendant = Dictionary::from_entries([
            (b"Subtype".as_slice(), name(b"CIDFontType2")),
            (b"BaseFont".as_slice(), name(b"CenturyGothic,Bold")),
        ]);
        let spec = ObjectReader::new(EmptySource)
            .read::<CidFontSpec>(&ObjectVariant::Dictionary(descendant))
            .expect("the descendant should decode");
        let map = spec
            .cid_to_unicode
            .expect("Century Gothic keeps the standard Macintosh glyph order");
        assert_eq!(map.get(Cid(39)), Some('D'));
        assert_eq!(map.get(Cid(40)), Some('E'));
        assert_eq!(map.get(Cid(54)), Some('S'));
        assert_eq!(map.get(Cid(258)), None);
    }

    #[test]
    fn non_embedded_verdana_maps_cids_through_its_glyph_order() {
        let descendant = Dictionary::from_entries([
            (b"Subtype".as_slice(), name(b"CIDFontType2")),
            (b"BaseFont".as_slice(), name(b"Verdana-Bold")),
            (b"CIDToGIDMap".as_slice(), name(b"Identity")),
        ]);
        let spec = ObjectReader::new(EmptySource)
            .read::<CidFontSpec>(&ObjectVariant::Dictionary(descendant))
            .expect("the descendant should decode");
        let map = spec
            .cid_to_unicode
            .expect("Verdana has a known glyph order");
        assert_eq!(map.get(Cid(57)), Some('V'));
        assert_eq!(map.get(Cid(285)), Some('\u{015A}'));
        assert_eq!(map.get(Cid(312)), Some('\u{0132}'));
        assert_eq!(map.get(Cid(488)), Some('\u{0410}'));
        assert_eq!(map.get(Cid(571)), None);
        assert_eq!(map.get(Cid(672)), None);
    }

    #[test]
    fn non_embedded_arial_maps_cyrillic_glyph_indices_but_tahoma_does_not() {
        let descendant_map = |font_name: &[u8]| {
            let descendant = Dictionary::from_entries([
                (b"Subtype".as_slice(), name(b"CIDFontType2")),
                (b"BaseFont".as_slice(), name(font_name)),
            ]);
            ObjectReader::new(EmptySource)
                .read::<CidFontSpec>(&ObjectVariant::Dictionary(descendant))
                .expect("the descendant should decode")
                .cid_to_unicode
                .expect("core fonts have a known glyph order")
        };
        let arial = descendant_map(b"Arial");
        assert_eq!(arial.get(Cid(312)), Some('\u{2190}'));
        assert_eq!(arial.get(Cid(570)), Some('\u{0410}'));
        assert_eq!(arial.get(Cid(597)), Some('\u{042B}'));
        assert_eq!(arial.get(Cid(493)), None);
        let tahoma = descendant_map(b"Tahoma");
        assert_eq!(tahoma.get(Cid(570)), None);
        assert_eq!(tahoma.get(Cid(672)), Some('\u{05D0}'));
    }

    #[test]
    fn non_embedded_font_names_with_spaces_keep_their_glyph_order() {
        let descendant_map = |font_name: &[u8]| {
            let descendant = Dictionary::from_entries([
                (b"Subtype".as_slice(), name(b"CIDFontType2")),
                (b"BaseFont".as_slice(), name(font_name)),
            ]);
            ObjectReader::new(EmptySource)
                .read::<CidFontSpec>(&ObjectVariant::Dictionary(descendant))
                .expect("the descendant should decode")
                .cid_to_unicode
                .expect("the font has a known glyph order")
        };
        let times = descendant_map(b"Times New Roman");
        assert_eq!(times.get(Cid(57)), Some('V'));
        assert_eq!(times.get(Cid(82)), Some('o'));
        for font_name in [b"Arial Black".as_slice(), b"Century Gothic".as_slice()] {
            let map = descendant_map(font_name);
            assert_eq!(map.get(Cid(36)), Some('A'));
            assert_eq!(map.get(Cid(258)), None);
        }
    }

    #[test]
    fn calibri_with_cid_to_gid_table_does_not_use_glyph_order() {
        let gid_table = StreamObject::new(7, 0, Dictionary::default(), [0_u8, 42].as_slice());
        let descendant = Dictionary::from_entries([
            (b"Subtype".as_slice(), name(b"CIDFontType2")),
            (b"BaseFont".as_slice(), name(b"Calibri")),
            (b"CIDToGIDMap".as_slice(), ObjectVariant::Stream(gid_table)),
        ]);
        let spec = ObjectReader::new(EmptySource)
            .read::<CidFontSpec>(&ObjectVariant::Dictionary(descendant))
            .expect("the descendant should decode");
        assert!(spec.cid_to_unicode.is_none());
    }

    #[test]
    fn type0_calibri_with_unusable_to_unicode_retains_glyph_order() {
        let descendant = Dictionary::from_entries([
            (b"Subtype".as_slice(), name(b"CIDFontType2")),
            (b"BaseFont".as_slice(), name(b"Calibri")),
        ]);
        // UTF-16LE CMap header with no bfchar/bfrange entries maps nothing.
        let utf16le_cmap: Vec<u8> = b"%!PS-Adobe-3.0 Resource-CMap\n"
            .iter()
            .flat_map(|byte| [*byte, 0])
            .collect();
        let to_unicode = StreamObject::new(8, 0, Dictionary::default(), utf16le_cmap);
        let font = Dictionary::from_entries([
            (b"Subtype".as_slice(), name(b"Type0")),
            (b"BaseFont".as_slice(), name(b"Calibri")),
            (b"Encoding".as_slice(), name(b"Identity-H")),
            (
                b"DescendantFonts".as_slice(),
                ObjectVariant::Array(vec![ObjectVariant::Dictionary(descendant)].into()),
            ),
            (b"ToUnicode".as_slice(), ObjectVariant::Stream(to_unicode)),
        ]);

        let spec = ObjectReader::new(EmptySource)
            .read::<PdfFontSpec>(&ObjectVariant::Dictionary(font))
            .expect("the font resource should decode");
        let PdfFontSpec::Type0(spec) = spec else {
            panic!("expected a Type 0 font");
        };
        assert_eq!(
            spec.descendant
                .cid_to_unicode
                .as_ref()
                .and_then(|map| map.get(Cid(258))),
            Some('a')
        );
    }
}
