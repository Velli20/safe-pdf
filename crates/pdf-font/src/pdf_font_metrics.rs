//! Glyph-width tables with their default-width rule.

use crate::{
    glyph_widths_map::GlyphWidthsMap,
    pdf::{FALLBACK_GLYPH_WIDTH, PdfMetrics, SimpleEncoding},
    standard14::Standard14Font,
};

impl PdfMetrics {
    /// Combines a font's explicit widths with the default width its kind declares.
    ///
    /// The declared default is a simple font's descriptor `/MissingWidth`, zero for a
    /// Type 3 font, and `/DW` or 1000 for a CID font. Without one, codes outside a
    /// `/Widths` table advance zero, and a font with no widths at all uses
    /// [`FALLBACK_GLYPH_WIDTH`].
    pub(crate) fn new(declared_default: Option<f32>, explicit: GlyphWidthsMap) -> Self {
        let default = declared_default.unwrap_or(if explicit.is_empty() {
            FALLBACK_GLYPH_WIDTH
        } else {
            0.0
        });
        Self { default, explicit }
    }

    /// Combines a non-embedded Standard 14 font's explicit widths with its default width,
    /// supplying the font's AFM widths for the encoded glyph names when the PDF lists none.
    ///
    /// Explicit `/Widths` entries remain authoritative. The default width follows the PDF's
    /// own table, so codes the AFM widths omit keep [`FALLBACK_GLYPH_WIDTH`].
    pub(crate) fn standard14(
        font: Standard14Font,
        declared_default: Option<f32>,
        explicit: GlyphWidthsMap,
        encoding: &SimpleEncoding,
    ) -> Self {
        let Self { default, explicit } = Self::new(declared_default, explicit);
        let explicit = if explicit.is_empty() {
            encoding
                .names
                .iter()
                .filter_map(|(code, name)| {
                    font.glyph_width(name.0.as_ref())
                        .map(|width| (u32::from(*code), width))
                })
                .collect()
        } else {
            explicit
        };
        Self { default, explicit }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing)]
mod tests {
    use super::*;
    use pdf_object_reader::dictionary::Dictionary;
    use pdf_object_reader::{EmptySource, ReadResult, object_variant::ObjectVariant};
    use std::collections::BTreeMap;

    fn read_metrics(dictionary: &Dictionary) -> ReadResult<PdfMetrics> {
        pdf_object_reader::ObjectReader::new(EmptySource)
            .read::<GlyphWidthsMap>(&ObjectVariant::Dictionary(dictionary.clone()))
            .map(|explicit| PdfMetrics::new(None, explicit))
    }

    fn make_dict(entries: Vec<(&[u8], ObjectVariant)>) -> Dictionary {
        let map: BTreeMap<Vec<u8>, ObjectVariant> = entries
            .into_iter()
            .map(|(k, v)| (k.to_vec(), v))
            .chain([(
                b"Subtype".to_vec(),
                pdf_object_reader::pdf_string::PdfString::from(
                    b"Type1",
                    pdf_object_reader::string_kind::StringKind::Name,
                ),
            )])
            .collect();
        Dictionary::from_iter(map)
    }

    fn int(n: i64) -> ObjectVariant {
        ObjectVariant::Integer(n)
    }

    fn real(n: f64) -> ObjectVariant {
        ObjectVariant::Real(n)
    }

    fn arr(items: Vec<ObjectVariant>) -> ObjectVariant {
        ObjectVariant::Array(items.into())
    }

    #[test]
    fn normal_widths_mapping() {
        let dict = make_dict(vec![
            (b"FirstChar", int(32)),
            (b"LastChar", int(34)),
            (b"Widths", arr(vec![real(250.0), real(300.0), real(400.0)])),
        ]);
        let result = read_metrics(&dict).unwrap();
        assert_eq!(result.explicit.get(32).unwrap(), 250.0);
        assert_eq!(result.explicit.get(33).unwrap(), 300.0);
        assert_eq!(result.explicit.get(34).unwrap(), 400.0);
        assert_eq!(result.explicit.get(35), None);
    }

    #[test]
    fn missing_widths_returns_default_metrics() {
        let dict = make_dict(vec![(b"FirstChar", int(0)), (b"LastChar", int(0))]);
        let result = read_metrics(&dict).unwrap();
        assert!(result.explicit.is_empty());
        assert_eq!(result.default, 500.0);
    }

    #[test]
    fn no_widths_no_firstchar_returns_default_metrics() {
        // Standard 14 fonts may have neither /Widths nor /FirstChar.
        let dict = make_dict(vec![]);
        let result = read_metrics(&dict).unwrap();
        assert!(result.explicit.is_empty());
        assert_eq!(result.default, 500.0);
    }

    #[test]
    fn first_char_greater_than_last_char_returns_empty() {
        let dict = make_dict(vec![
            (b"FirstChar", int(100)),
            (b"LastChar", int(50)),
            (b"Widths", arr(vec![real(500.0)])),
        ]);
        let result = read_metrics(&dict).unwrap();
        assert!(result.explicit.is_empty());
        assert_eq!(result.default, 500.0);
    }

    #[test]
    fn oversized_array_is_truncated() {
        // LastChar - FirstChar + 1 = 2, but array has 5 entries.
        let dict = make_dict(vec![
            (b"FirstChar", int(10)),
            (b"LastChar", int(11)),
            (
                b"Widths",
                arr(vec![
                    real(100.0),
                    real(200.0),
                    real(300.0),
                    real(400.0),
                    real(500.0),
                ]),
            ),
        ]);
        let result = read_metrics(&dict).unwrap();
        assert_eq!(result.explicit.get(10).unwrap(), 100.0);
        assert_eq!(result.explicit.get(11).unwrap(), 200.0);
        assert_eq!(result.explicit.get(12), None);
    }

    #[test]
    fn undersized_array_maps_available_entries() {
        // LastChar - FirstChar + 1 = 3, but array only has 1 entry.
        let dict = make_dict(vec![
            (b"FirstChar", int(65)),
            (b"LastChar", int(67)),
            (b"Widths", arr(vec![real(600.0)])),
        ]);
        let result = read_metrics(&dict).unwrap();
        assert_eq!(result.explicit.get(65).unwrap(), 600.0);
        assert_eq!(result.explicit.get(66), None);
    }

    #[test]
    fn single_char_range() {
        let dict = make_dict(vec![
            (b"FirstChar", int(0)),
            (b"LastChar", int(0)),
            (b"Widths", arr(vec![real(1000.0)])),
        ]);
        let result = read_metrics(&dict).unwrap();
        assert_eq!(result.explicit.get(0).unwrap(), 1000.0);
        assert_eq!(result.explicit.get(1), None);
    }
}
