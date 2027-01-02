//! Allocation-free decoding of PDF text strings into logical glyph inputs.
//!
//! This module deliberately stops before selecting a physical font face. PDF character codes can
//! identify a glyph by glyph ID, glyph name, or CID, and can independently map to one or more
//! Unicode scalars. Keeping those concerns separate lets layout choose a primary or fallback face
//! without allocating an intermediate decoded-text collection.

use crate::error::TextError;
use pdf_cmap::{Cid, CidMapping, PdfCode, ToUnicodeMap, UnicodeSequence, WritingMode};
use pdf_font::{
    CidFontSpec, GlyphId, GlyphName, PDF_GLYPH_SPACE_UNITS_PER_EM, PdfFontSpec, PdfMetrics,
    SimpleEncoding, Type0FontSpec,
};
use pdf_graphics::{point::Point, transform::Transform};

/// Borrowed glyph-selection data valid only while its font specification is borrowed.
pub(crate) enum GlyphSelector<'a> {
    /// A glyph ID supplied by a CID-to-GID map.
    GlyphId(GlyphId),
    /// A glyph name borrowed from a simple or Type 3 font encoding difference.
    GlyphName(&'a GlyphName),
    /// A CID to interpret according to the selected descendant font.
    Cid(Cid),
    /// No explicit selector was available; layout may still select by Unicode.
    Unspecified,
}

/// One decoded PDF character code ready for face selection and positioning.
pub(crate) struct DecodedGlyph<'a> {
    /// Original variable-width PDF code, retained for word-spacing semantics.
    pub(crate) source_code: PdfCode,
    /// Font-specific selector used before falling back to Unicode lookup.
    pub(crate) selector: GlyphSelector<'a>,
    /// Text-extraction mapping associated with the source code.
    pub(crate) unicode: UnicodeSequence,
    /// PDF-specified advance in text space per unit of font size.
    pub(crate) advance: Point,
    /// Whether the PDF states the glyph's width, rather than leaving it to be assumed.
    pub(crate) declared_width: bool,
    /// Position vector from the glyph's horizontal origin to its vertical origin, in text space
    /// per unit of font size; zero in horizontal writing.
    pub(crate) vertical_origin: Point,
}

impl DecodedGlyph<'_> {
    /// The source code's byte when it is a one-byte code.
    #[inline]
    pub(crate) fn single_byte_code(&self) -> Option<u8> {
        (self.source_code.byte_len() == 1)
            .then(|| u8::try_from(self.source_code.value()).ok())
            .flatten()
    }

    /// Whether word spacing applies to this glyph: PDF applies it to the single-byte code
    /// `0x20` only, whatever its Unicode mapping.
    #[inline]
    pub(crate) fn is_word_space(&self) -> bool {
        self.single_byte_code() == Some(0x20)
    }

    /// The first Unicode scalar the glyph maps to; a multi-scalar mapping still describes one
    /// glyph, so this scalar alone selects it by Unicode.
    #[inline]
    pub(crate) fn character(&self) -> Option<char> {
        self.unicode.as_slice().first().copied()
    }
}

/// The space a font states its widths and position vectors in.
#[derive(Clone, Copy)]
enum GlyphSpace {
    /// Thousandths of text space, as every font but Type 3 states them.
    Thousandths,
    /// The linear part of a Type 3 font matrix, mapping glyph space to text space.
    FontMatrix(Transform),
}

impl GlyphSpace {
    /// Converts `point` into text space per unit of font size.
    #[inline]
    fn to_text_space(self, point: Point) -> Point {
        match self {
            Self::Thousandths => Point::new(
                point.x / PDF_GLYPH_SPACE_UNITS_PER_EM,
                point.y / PDF_GLYPH_SPACE_UNITS_PER_EM,
            ),
            Self::FontMatrix(matrix) => matrix.map_point(point),
        }
    }
}

/// Decodes `bytes` and immediately passes each logical glyph to `consume`.
///
/// A visitor keeps borrowed glyph names usable without boxing a heterogeneous iterator and avoids
/// materializing a second collection after a CMap has decoded the source bytes. Type 0 fonts are
/// decoded one variable-width CMap entry at a time; simple and Type 3 fonts consume one byte per
/// entry. Unicode comes from `/ToUnicode` first, then the descendant CID map or the source byte as
/// appropriate for that font kind.
///
/// The visitor is called in source order. Its error is returned immediately, so callers never
/// observe later characters after a layout or font-resolution failure.
pub(crate) fn decode_pdf_text<'a, E>(
    spec: &'a PdfFontSpec,
    bytes: &[u8],
    mut consume: impl FnMut(DecodedGlyph<'a>) -> Result<(), E>,
) -> Result<(), E>
where
    E: From<TextError>,
{
    match spec {
        PdfFontSpec::Type0(font) => decode_type0(font, bytes, &mut consume),
        PdfFontSpec::Simple(font) => decode_one_byte_font(
            &font.encoding,
            &font.metrics,
            font.to_unicode.as_deref(),
            GlyphSpace::Thousandths,
            bytes,
            &mut consume,
        ),
        PdfFontSpec::Type3(font) => decode_one_byte_font(
            &font.encoding,
            &font.metrics,
            font.to_unicode.as_deref(),
            GlyphSpace::FontMatrix(font.font_matrix.linear()),
            bytes,
            &mut consume,
        ),
    }
}

/// Streams a composite-font string through its variable-width encoding CMap.
///
/// This function owns only iteration and forward-progress validation. Conversion of an individual
/// CMap result into a logical glyph is delegated to [`decode_type0_mapping`].
fn decode_type0<'a, E>(
    font: &'a Type0FontSpec,
    bytes: &[u8],
    consume: &mut impl FnMut(DecodedGlyph<'a>) -> Result<(), E>,
) -> Result<(), E>
where
    E: From<TextError>,
{
    let mut remaining = bytes;
    while let Some(mapping) = font
        .encoding
        .decode_next(remaining)
        .map_err(TextError::from)
        .map_err(E::from)?
    {
        consume(decode_type0_mapping(font, mapping))?;
        remaining = advance_type0_input(bytes, remaining, mapping.source).map_err(E::from)?;
    }
    Ok(())
}

/// Converts one CMap result into the selector, Unicode mapping, and PDF advance used by layout.
///
/// Under a vertical encoding CMap the glyph advances by its `/W2` or `/DW2` displacement and is
/// drawn displaced by its position vector; otherwise it advances by its `/W` or `/DW` width.
fn decode_type0_mapping(font: &Type0FontSpec, mapping: CidMapping) -> DecodedGlyph<'static> {
    let metrics = &font.descendant.metrics;
    let width = metrics.width(mapping.cid.0);
    let w0 = width.value();
    let vertical = (font.encoding.writing_mode() == WritingMode::Vertical)
        .then(|| font.descendant.vertical.get(mapping.cid.0, w0));
    DecodedGlyph {
        source_code: mapping.source,
        selector: type0_selector(&font.descendant, mapping.cid),
        unicode: type0_unicode(font, mapping),
        advance: GlyphSpace::Thousandths.to_text_space(
            vertical.map_or_else(|| Point::new(w0, 0.0), |metric| Point::new(0.0, metric.w1y)),
        ),
        declared_width: width.is_declared(),
        vertical_origin: GlyphSpace::Thousandths
            .to_text_space(vertical.map(|metric| metric.position).unwrap_or_default()),
    }
}

/// Selects the descendant glyph identifier associated with a CID.
///
/// Either descendant subtype first consults its optional CID-to-GID table, which a CIDFontType0
/// with a name-keyed program relies on to address its glyphs. A missing, out-of-range, or
/// non-`usize` CID remains a CID so later face selection can recover by Unicode or use the
/// conventional identity mapping.
fn type0_selector(descendant: &CidFontSpec, cid: Cid) -> GlyphSelector<'static> {
    descendant
        .cid_to_gid
        .glyph(cid)
        .map(GlyphSelector::GlyphId)
        .unwrap_or(GlyphSelector::Cid(cid))
}

/// Resolves extraction Unicode for one composite-font mapping.
///
/// The source-code `/ToUnicode` map is authoritative. The descendant's best-effort CID map is used only
/// when `/ToUnicode` has no entry.
fn type0_unicode(font: &Type0FontSpec, mapping: CidMapping) -> UnicodeSequence {
    font.to_unicode
        .as_deref()
        .and_then(|map| map.map(mapping.source))
        .or_else(|| {
            font.descendant
                .cid_to_unicode
                .as_ref()?
                .get(mapping.cid)
                .map(Into::into)
        })
        .unwrap_or_default()
}

/// Advances past one streamed CMap result and rejects an invalid consumed length.
///
/// [`crate::pdf::PdfCMap`] requires forward progress, but this boundary still validates custom
/// implementations before slicing their untrusted byte count from the source.
fn advance_type0_input<'a>(
    original: &[u8],
    remaining: &'a [u8],
    source: PdfCode,
) -> Result<&'a [u8], TextError> {
    remaining
        .get(usize::from(source.byte_len())..)
        .ok_or_else(|| TextError::InvalidCharacterCode {
            offset: original.len().saturating_sub(remaining.len()),
        })
}

/// Decodes the one-byte representation shared by simple and Type 3 PDF fonts.
///
/// Encoding names remain borrowed from `encoding`. Widths come from the explicit PDF table when
/// present and otherwise from its normalized default, and are stated in `glyph_space`. The source
/// byte is used as Unicode only when no `/ToUnicode` entry exists and the encoding neither names
/// a standard glyph for it nor names it `.notdef`.
fn decode_one_byte_font<'a, E>(
    encoding: &'a SimpleEncoding,
    metrics: &PdfMetrics,
    to_unicode: Option<&ToUnicodeMap>,
    glyph_space: GlyphSpace,
    bytes: &[u8],
    consume: &mut impl FnMut(DecodedGlyph<'a>) -> Result<(), E>,
) -> Result<(), E>
where
    E: From<TextError>,
{
    bytes.iter().copied().try_for_each(|code| {
        consume(
            decode_one_byte_mapping(encoding, metrics, to_unicode, glyph_space, code)
                .map_err(E::from)?,
        )
    })
}

/// Converts one byte into its borrowed name selector, Unicode mapping, and PDF advance.
///
/// A code the encoding names `.notdef` has no Unicode unless `/ToUnicode` gives one: the
/// encoding says it draws no character, so its byte is not read as Latin-1.
#[inline]
fn decode_one_byte_mapping<'a>(
    encoding: &'a SimpleEncoding,
    metrics: &PdfMetrics,
    to_unicode: Option<&ToUnicodeMap>,
    glyph_space: GlyphSpace,
    code: u8,
) -> Result<DecodedGlyph<'a>, TextError> {
    let source = PdfCode::new(u32::from(code), 1)?;
    let width = metrics.width(u32::from(code));
    let name = encoding.names.get(&code);
    let unicode = to_unicode
        .and_then(|map| map.map(source))
        .unwrap_or_else(|| match name {
            Some(GlyphName(name)) if name.as_ref() == b".notdef" => UnicodeSequence::default(),
            _ => name
                .and_then(|name| {
                    pdf_font::glyph_name_to_unicode::glyph_name_to_unicode(name.0.as_ref())
                })
                .unwrap_or_else(|| char::from(code))
                .into(),
        });
    Ok(DecodedGlyph {
        source_code: source,
        selector: name
            .map(GlyphSelector::GlyphName)
            .unwrap_or(GlyphSelector::Unspecified),
        unicode,
        advance: glyph_space.to_text_space(Point::new(width.value(), 0.0)),
        declared_width: width.is_declared(),
        vertical_origin: Point::default(),
    })
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::text_parameters::TextParameters;
    use pdf_cmap::Type0EncodingCMap;
    use pdf_font::cid_vertical_metrics::CidVerticalMetrics;
    use pdf_font::glyph_widths_map::GlyphWidthsMap;
    use pdf_font::{CidFontKind, CidSystemInfo, CidToGidMap, GlyphWidth, PdfFontDescriptor};
    use pdf_object_reader::object_variant::ObjectVariant;
    use pdf_object_reader::{EmptySource, ObjectReader, dictionary::Dictionary};
    use std::sync::Arc;

    fn descendant(vertical: CidVerticalMetrics, cid_to_gid: CidToGidMap) -> CidFontSpec {
        CidFontSpec {
            kind: CidFontKind::Type0,
            descriptor: PdfFontDescriptor::default(),
            program: None,
            system_info: CidSystemInfo::default(),
            metrics: PdfMetrics {
                default: GlyphWidth::Assumed(1000.0),
                explicit: GlyphWidthsMap::default(),
            },
            vertical,
            cid_to_gid,
            cid_to_unicode: None,
        }
    }

    #[test]
    fn identity_v_advances_down_and_offsets_by_position_vector() {
        // `/W2 [5 [-500 300 700]]` with the default `/DW2 [880 -1000]`.
        let w2 = ObjectVariant::Array(
            vec![
                ObjectVariant::Integer(5),
                ObjectVariant::Array(
                    vec![
                        ObjectVariant::Integer(-500),
                        ObjectVariant::Integer(300),
                        ObjectVariant::Integer(700),
                    ]
                    .into(),
                ),
            ]
            .into(),
        );
        let vertical = ObjectReader::new(EmptySource)
            .read::<CidVerticalMetrics>(&ObjectVariant::Dictionary(Dictionary::from_entries([(
                b"W2".as_slice(),
                w2,
            )])))
            .unwrap();
        let spec = PdfFontSpec::Type0(Type0FontSpec {
            base_font: Arc::from(b"Test".as_slice()),
            encoding: Arc::new(Type0EncodingCMap::from_name(b"Identity-V").unwrap()),
            descendant: descendant(vertical, CidToGidMap::Identity),
            to_unicode: None,
        });
        let mut glyphs = Vec::new();
        decode_pdf_text::<TextError>(&spec, &[0, 1, 0, 5], |glyph| {
            glyphs.push((glyph.advance, glyph.vertical_origin));
            Ok(())
        })
        .unwrap();
        assert_eq!(
            glyphs,
            [
                (Point::new(0.0, -1.0), Point::new(0.5, 0.88)),
                (Point::new(0.0, -0.5), Point::new(0.3, 0.7)),
            ]
        );
    }

    #[test]
    fn word_spacing_applies_only_to_single_byte_space_code() {
        let parameters = TextParameters {
            font_size: 1.0,
            word_spacing: 2.0,
            ..TextParameters::default()
        };
        let advance = |byte_len| {
            let decoded = DecodedGlyph {
                source_code: PdfCode::new(0x20, byte_len).unwrap(),
                selector: GlyphSelector::Unspecified,
                unicode: UnicodeSequence::default(),
                advance: Point::default(),
                declared_width: false,
                vertical_origin: Point::default(),
            };
            parameters
                .advance(
                    Point::new(0.5, 0.0),
                    decoded.is_word_space(),
                    WritingMode::Horizontal,
                )
                .x
        };
        assert_eq!(advance(1), 2.5);
        assert_eq!(advance(2), 0.5);
    }

    #[test]
    fn cid_font_type0_applies_cid_to_gid_table() {
        let descendant = descendant(
            CidVerticalMetrics::default(),
            CidToGidMap::Table([0, 7, 17].into()),
        );
        assert!(matches!(
            type0_selector(&descendant, Cid(2)),
            GlyphSelector::GlyphId(GlyphId(17))
        ));
        assert!(matches!(
            type0_selector(&descendant, Cid(3)),
            GlyphSelector::Cid(Cid(3))
        ));
    }

    #[test]
    fn code_named_notdef_has_no_unicode() {
        let encoding = SimpleEncoding {
            names: [(
                194,
                GlyphName(pdf_object_reader::inline_bytes::InlineBytes::from_bytes(
                    b".notdef",
                )),
            )]
            .into(),
        };
        let metrics = PdfMetrics {
            default: GlyphWidth::Assumed(0.0),
            explicit: GlyphWidthsMap::default(),
        };
        let decoded =
            decode_one_byte_mapping(&encoding, &metrics, None, GlyphSpace::Thousandths, 194)
                .unwrap();
        assert_eq!(decoded.character(), None);
    }
}
