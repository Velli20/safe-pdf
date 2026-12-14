//! Vertical glyph forms an OpenType face substitutes for upright vertical writing.
//!
//! A face lists the glyphs that change shape or position in vertical lines, such as
//! punctuation, small kana and the prolonged sound mark, under its `vert` GSUB feature. Those
//! lookups are single substitutions, so one glyph maps to at most one vertical form.

use read_fonts::{
    FontRef, TableProvider,
    tables::gsub::{Gsub, SingleSubst, SubstitutionLookupList, SubstitutionSubtables},
    types::{GlyphId, GlyphId16, Tag},
};

/// GSUB feature that selects vertical alternates.
const VERTICAL_ALTERNATES: Tag = Tag::new(b"vert");

/// The single-substitution lookups of a face's `vert` feature.
pub(crate) struct VerticalSubstitution<'a> {
    /// The face's GSUB table, whose lookup list is resolved on use because the typed list
    /// cannot be shared between threads.
    gsub: Gsub<'a>,
    /// Indices of the `vert` lookups into `lookups`, in lookup-list order, without repeats.
    indices: Vec<u16>,
}

impl<'a> VerticalSubstitution<'a> {
    /// Reads the `vert` lookups of `font`, or `None` when it has no readable GSUB table or
    /// no such feature.
    pub(crate) fn read(font: &FontRef<'a>) -> Option<Self> {
        let gsub = font.gsub().ok()?;
        let features = gsub.feature_list().ok()?;
        let mut indices: Vec<u16> = features
            .feature_records()
            .iter()
            .filter(|record| record.feature_tag() == VERTICAL_ALTERNATES)
            .filter_map(|record| record.feature(features.offset_data()).ok())
            .flat_map(|feature| {
                feature
                    .lookup_list_indices()
                    .iter()
                    .map(|index| index.get())
            })
            .collect();
        if indices.is_empty() {
            return None;
        }
        indices.sort_unstable();
        indices.dedup();
        Some(Self { gsub, indices })
    }

    /// The vertical form of `glyph`, after applying every `vert` lookup in order, or `None`
    /// when no lookup substitutes it.
    pub(crate) fn substitute(&self, glyph: GlyphId) -> Option<GlyphId> {
        let lookups = self.gsub.lookup_list().ok()?;
        let substituted = self
            .indices
            .iter()
            .fold(glyph, |current, index| apply(&lookups, *index, current));
        (substituted != glyph).then_some(substituted)
    }
}

/// Applies lookup `index` of `lookups` to `glyph`, returning it unchanged when the lookup is
/// not a single substitution or does not cover it.
fn apply(lookups: &SubstitutionLookupList<'_>, index: u16, glyph: GlyphId) -> GlyphId {
    let Ok(lookup) = lookups.lookups().get(usize::from(index)) else {
        return glyph;
    };
    let Ok(SubstitutionSubtables::Single(subtables)) = lookup.subtables() else {
        return glyph;
    };
    let Ok(glyph16) = GlyphId16::try_from(glyph) else {
        return glyph;
    };
    subtables
        .iter()
        .filter_map(Result::ok)
        .find_map(|subtable| match subtable {
            SingleSubst::Format1(table) => {
                table.coverage().ok()?.get(glyph16)?;
                // The delta wraps modulo 65536, as the format defines it.
                let raw = glyph16.to_u16().wrapping_add_signed(table.delta_glyph_id());
                Some(GlyphId::from(raw))
            }
            SingleSubst::Format2(table) => {
                let coverage_index = table.coverage().ok()?.get(glyph16)?;
                table
                    .substitute_glyph_ids()
                    .get(usize::from(coverage_index))
                    .map(|substitute| GlyphId::from(substitute.get()))
            }
        })
        .unwrap_or(glyph)
}
