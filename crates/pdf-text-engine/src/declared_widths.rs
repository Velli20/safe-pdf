//! Widths of characters that a document states for a font.

use num_traits::ToPrimitive;
use pdf_font::{FontFace, PDF_GLYPH_SPACE_UNITS_PER_EM, PdfFontSpec};

use crate::{
    error::TextError, pdf_glyph_placement::FaceMetrics, pdf_text_decoder::decode_pdf_text,
    pdf_text_encoder::PdfTextEncoder,
};

/// The characters that are measured, which almost all fonts for Western text have.
const MEASURED: &str = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789";
/// The fewest characters that tell something about the widths of a font.
const FEWEST: usize = 8;

/// The widths of common characters in a font of a document.
#[derive(Clone)]
pub(crate) struct DeclaredWidths(Vec<DeclaredWidth>);

/// The width of one character.
#[derive(Clone)]
struct DeclaredWidth {
    /// The character.
    character: char,
    /// How wide it is, in fractions of the font size.
    width: f32,
}

impl DeclaredWidths {
    /// Reads those that `font` states for characters it has codes for.
    ///
    /// # Errors
    /// Propagates character decoding failures.
    pub(crate) fn of(font: &PdfFontSpec) -> Result<Self, TextError> {
        let encoder = PdfTextEncoder::new(font)?;
        let mut widths = Vec::with_capacity(MEASURED.len());
        for character in MEASURED.chars() {
            let Some(code) = encoder.code(character) else {
                continue;
            };
            let codes: Vec<u8> = code.bytes().collect();
            decode_pdf_text(font, &codes, |decoded| {
                let width = decoded.advance.x;
                let is_stated = decoded.declared_width && width > 0.0;
                if is_stated && decoded.character() == Some(character) {
                    widths.push(DeclaredWidth { character, width });
                }
                Ok::<(), TextError>(())
            })?;
        }
        Ok(Self(widths))
    }

    /// How much the widths of the characters in `face` differ from these on average, in
    /// thousandths of an em. `None` when too few can be compared.
    pub(crate) fn difference_from(&self, face: &dyn FontFace) -> Option<u16> {
        let metrics = FaceMetrics::of(face);
        let differences = self.0.iter().filter_map(|declared| {
            let glyph = face.glyph_for_char(declared.character)?;
            let advance = face.horizontal_advance(glyph).ok()??;
            Some((metrics.in_em(advance) - declared.width).abs())
        });
        let differences: Vec<f32> = differences.collect();
        if differences.len() < FEWEST {
            return None;
        }
        let average = differences.iter().sum::<f32>() / differences.len().to_f32()?;
        (average * PDF_GLYPH_SPACE_UNITS_PER_EM).round().to_u16()
    }
}
