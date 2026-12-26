//! The glyphs a document draws and the text they stand for.

use std::collections::BTreeMap;

use pdf_cmap::UnicodeSequence;
use pdf_font::GlyphId;

use crate::{
    font_program::FontProgram,
    shaped_text::{ShapedText, TextCluster},
};

/// The glyphs of a font the document draws, each with the text it stands for.
///
/// Subsetting keeps these glyphs, and the text becomes the `/ToUnicode` map.
#[derive(Debug, Clone, Default)]
pub(crate) struct GlyphUsage {
    /// The text of each used glyph. It is empty for one that so far only stands for text
    /// together with others.
    pub(crate) glyphs: BTreeMap<GlyphId, UnicodeSequence>,
}

impl GlyphUsage {
    /// Adds the glyphs of `text`, which was shaped with `program`.
    ///
    /// A glyph keeps the first text it is given, since text already drawn relies on it.
    pub(crate) fn record(&mut self, text: &ShapedText, program: &FontProgram) {
        for cluster in text.clusters() {
            for glyph in cluster.glyphs {
                let known = self.glyphs.entry(glyph.glyph).or_default();
                if *known != UnicodeSequence::Empty {
                    continue;
                }
                // A character's own glyph stands for that character alone, even where the
                // cluster also covers accents or characters without an appearance.
                let nominal = cluster
                    .text
                    .chars()
                    .find(|character| program.nominal_glyph(*character) == Some(glyph.glyph));
                *known = match (nominal, cluster.glyphs) {
                    (Some(character), _) => character.into(),
                    (None, [_]) => cluster.text.chars().collect(),
                    (None, _) => UnicodeSequence::Empty,
                };
            }
        }
    }

    /// Whether the texts recorded for the cluster's glyphs add up to the cluster's text.
    pub(crate) fn conveys(&self, cluster: &TextCluster<'_>) -> bool {
        cluster
            .glyphs
            .iter()
            .filter_map(|glyph| self.glyphs.get(&glyph.glyph))
            .flat_map(|text| text.as_slice().iter().copied())
            .eq(cluster.text.chars())
    }
}
