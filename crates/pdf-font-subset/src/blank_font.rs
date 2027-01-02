//! Font programs whose glyphs draw nothing.

use read_fonts::types::{FWord, Tag, UfWord};
use write_fonts::{
    FontBuilder,
    tables::{
        head::Head,
        hhea::Hhea,
        hmtx::{Hmtx, LongMetric},
        loca::Loca,
        maxp::Maxp,
    },
};

use crate::{
    error::FontSubsetError,
    font_subset::{FontSubset, SubsetFormat},
};

/// The bytes of the outline table. No glyph refers to them, but some readers refuse an empty
/// table.
const UNUSED_OUTLINES: &[u8] = &[0; 4];

/// A font program for text that is not seen. Its glyphs have advances, but no outlines.
#[derive(Debug, Clone, Copy)]
pub struct BlankFont<'a> {
    /// The PostScript name.
    pub name: &'a str,
    /// The size of the em square that the other numbers are fractions of.
    pub units_per_em: u16,
    /// How far lines reach above the baseline.
    pub ascent: i16,
    /// How far lines reach below the baseline, which is negative.
    pub descent: i16,
    /// The advances of the glyphs, in the order of their indices.
    pub advances: &'a [u16],
}

impl BlankFont<'_> {
    /// Assembles the program.
    ///
    /// # Errors
    /// Fails when it has more glyphs than fonts can have.
    pub fn build(&self) -> Result<FontSubset, FontSubsetError> {
        let glyph_count = u16::try_from(self.advances.len())?;
        let widest = self.advances.iter().copied().max().unwrap_or_default();
        let head = Head {
            units_per_em: self.units_per_em,
            y_min: self.descent,
            x_max: i16::try_from(widest)?,
            y_max: self.ascent,
            ..Head::default()
        };
        let hhea = Hhea {
            ascender: FWord::new(self.ascent),
            descender: FWord::new(self.descent),
            advance_width_max: UfWord::new(widest),
            caret_slope_rise: 1,
            number_of_h_metrics: glyph_count,
            ..Hhea::default()
        };
        let metrics = self.advances.iter();
        let metrics = metrics.map(|advance| LongMetric::new(*advance, 0));
        // A program with outlines has to state all of its limits.
        let maxp = Maxp {
            num_glyphs: glyph_count,
            max_points: Some(0),
            max_contours: Some(0),
            max_composite_points: Some(0),
            max_composite_contours: Some(0),
            max_zones: Some(1),
            max_twilight_points: Some(0),
            max_storage: Some(0),
            max_function_defs: Some(0),
            max_instruction_defs: Some(0),
            max_stack_elements: Some(0),
            max_size_of_instructions: Some(0),
            max_component_elements: Some(0),
            max_component_depth: Some(0),
        };
        let offsets = vec![0; self.advances.len().saturating_add(1)];

        let mut builder = FontBuilder::new();
        builder
            .add_table(&head)?
            .add_table(&hhea)?
            .add_table(&Hmtx::new(metrics.collect(), Vec::new()))?
            .add_table(&maxp)?
            .add_table(&Loca::new(offsets))?
            .add_raw(Tag::new(b"glyf"), UNUSED_OUTLINES);
        Ok(FontSubset {
            data: builder.build(),
            format: SubsetFormat::TrueType,
            name: self.name.to_owned(),
        })
    }
}
