//! Best-effort font descriptor metadata and CID collection information.

use crate::{
    flags::FontFlags,
    font::LineMetrics,
    font_traits::FontStretch,
    pdf::{CidSystemInfo, PDF_GLYPH_SPACE_UNITS_PER_EM, PdfFontDescriptor},
    type0_font_spec::CidToUnicode,
};
use num_traits::ToPrimitive;
use pdf_cmap::predefined::PredefinedCMap;
use pdf_object_reader::pdf_name::PdfName;
use pdf_object_reader::{FromPdfObject, ObjectAccess, ObjectContext, ReadResult};

impl FromPdfObject for PdfFontDescriptor {
    /// Reads a FontDescriptor dictionary, not the enclosing font dictionary, tolerating
    /// malformed optional metadata.
    ///
    /// The declared `/Ascent` and `/Descent` become a line extent as viewers lay out form
    /// text: a positive descent is read as its negation.
    fn from_pdf_object(
        mut context: ObjectContext<'_, impl ObjectAccess + ?Sized>,
    ) -> ReadResult<Self> {
        let mut entries = context.entries()?;
        let missing_width = entries.lenient(b"MissingWidth");
        let ascent: f32 = entries.lenient(b"Ascent").unwrap_or_default();
        let descent: f32 = entries.lenient(b"Descent").unwrap_or_default();
        let descent = if descent > MISSIGNED_DESCENT {
            -descent
        } else {
            descent
        };
        let line = (ascent != 0.0 || descent != 0.0).then_some(LineMetrics {
            ascent: ascent / PDF_GLYPH_SPACE_UNITS_PER_EM,
            descent: descent / PDF_GLYPH_SPACE_UNITS_PER_EM,
        });
        // Malformed flags are treated as absent.
        let flags = entries.lenient::<FontFlags>(b"Flags").unwrap_or_default();
        let weight = entries.lenient::<f32>(b"FontWeight");
        Ok(Self {
            flags,
            missing_width,
            line,
            weight: weight.and_then(|weight| weight.to_u16()),
            stretch: entries.lenient(b"FontStretch"),
        })
    }
}

impl FromPdfObject for FontStretch {
    /// Reads the name of a width.
    fn from_pdf_object(context: ObjectContext<'_, impl ObjectAccess + ?Sized>) -> ReadResult<Self> {
        let name = context.decode::<PdfName>()?;
        Ok(Self(match &*name {
            b"UltraCondensed" => 1,
            b"ExtraCondensed" => 2,
            b"Condensed" => 3,
            b"SemiCondensed" => 4,
            b"SemiExpanded" => 6,
            b"Expanded" => 7,
            b"ExtraExpanded" => 8,
            b"UltraExpanded" => 9,
            _ => return Ok(Self::NORMAL),
        }))
    }
}

/// A declared `/Descent` above this many thousandths of an em is a depth written without
/// its sign; smaller positive values are too close to the baseline to tell apart and are
/// kept as they are.
const MISSIGNED_DESCENT: f32 = 10.0;

impl FromPdfObject for CidSystemInfo {
    /// Reads optional collection fields independently so malformed hints remain non-fatal.
    fn from_pdf_object(context: ObjectContext<'_, impl ObjectAccess + ?Sized>) -> ReadResult<Self> {
        let mut context = context.dictionary()?;
        Ok(Self {
            registry: context.lenient(b"Registry").unwrap_or_default(),
            ordering: context.lenient(b"Ordering").unwrap_or_default(),
            supplement: context.lenient(b"Supplement").unwrap_or_default(),
        })
    }
}

/// Names of a character collection's predefined Unicode CMaps in both writing modes.
struct UnicodeCMapNames {
    /// The horizontal Unicode CMap.
    horizontal: &'static [u8],
    /// The vertical Unicode CMap, which maps characters to their vertical-form CIDs.
    vertical: &'static [u8],
    /// The EUC or Big5 CMap whose one-byte ASCII codes select the half-width Latin CIDs.
    ascii: &'static [u8],
}

impl CidSystemInfo {
    /// Finds the collection-based Unicode fallback when the ordering is known.
    ///
    /// The horizontal Unicode CMap leaves the collection's vertical-form and half-width Latin
    /// CIDs unmapped; the vertical Unicode CMap and the one-byte codes of the EUC or Big5 CMap
    /// fill those gaps.
    pub(crate) fn cid_to_unicode_map(&self) -> Option<CidToUnicode> {
        let names = match self.ordering.as_ref() {
            b"Japan1" => UnicodeCMapNames {
                horizontal: b"UniJIS-UCS2-HW-H",
                vertical: b"UniJIS-UCS2-HW-V",
                ascii: b"EUC-H",
            },
            b"GB1" => UnicodeCMapNames {
                horizontal: b"UniGB-UCS2-H",
                vertical: b"UniGB-UCS2-V",
                ascii: b"GB-EUC-H",
            },
            b"CNS1" => UnicodeCMapNames {
                horizontal: b"UniCNS-UCS2-H",
                vertical: b"UniCNS-UCS2-V",
                ascii: b"ETen-B5-H",
            },
            b"Korea1" => UnicodeCMapNames {
                horizontal: b"UniKS-UCS2-H",
                vertical: b"UniKS-UCS2-V",
                ascii: b"KSC-EUC-H",
            },
            _ => return None,
        };
        let horizontal = PredefinedCMap::from_name(names.horizontal).ok()??;
        let vertical = PredefinedCMap::from_name(names.vertical).ok().flatten();
        let ascii = PredefinedCMap::from_name(names.ascii).ok().flatten();
        Some(CidToUnicode::collection(
            horizontal.cid_to_unicode(),
            vertical.as_ref().map(PredefinedCMap::cid_to_unicode),
            ascii.as_ref().map(PredefinedCMap::ascii_cid_to_unicode),
        ))
    }
}
