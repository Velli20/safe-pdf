//! Text shaped with an embedded font.

use std::ops::Range;

use pdf_font::GlyphId;
use pdf_graphics::point::Point;
use pdf_object_writer::ObjectRef;

use crate::embedded_font::EmbeddedFont;

/// One positioned glyph of shaped text.
#[derive(Debug, Clone, PartialEq)]
pub struct ShapedGlyph {
    /// The glyph.
    pub glyph: GlyphId,
    /// The bytes of the source text the glyph stands for.
    pub cluster: Range<usize>,
    /// The distance to the next glyph, in user space units.
    pub advance: f32,
    /// The displacement from the glyph's normal position, in user space units.
    pub offset: Point,
}

/// Text turned into positioned glyphs of one font and size.
#[derive(Debug, Clone)]
pub struct ShapedText {
    /// The font.
    pub font: ObjectRef<EmbeddedFont>,
    /// The font size in user space units.
    pub size: f32,
    /// The source text.
    pub text: String,
    /// The glyphs in drawing order.
    pub glyphs: Vec<ShapedGlyph>,
}

/// The glyphs that together stand for one piece of the source text.
pub struct TextCluster<'a> {
    /// The glyphs in drawing order; at least one.
    pub glyphs: &'a [ShapedGlyph],
    /// The text they stand for.
    pub text: &'a str,
}

impl ShapedText {
    /// The distance from the start of the text to its end.
    #[must_use]
    pub fn width(&self) -> f32 {
        self.glyphs.iter().map(|glyph| glyph.advance).sum()
    }

    /// Whether the font has a glyph for all of the text.
    #[must_use]
    pub fn is_complete(&self) -> bool {
        self.glyphs.iter().all(|glyph| glyph.glyph != GlyphId(0))
    }

    /// The clusters in drawing order.
    pub fn clusters(&self) -> impl Iterator<Item = TextCluster<'_>> {
        self.glyphs
            .chunk_by(|glyph, next| glyph.cluster == next.cluster)
            .map(|glyphs| TextCluster {
                glyphs,
                text: glyphs
                    .first()
                    .and_then(|glyph| self.text.get(glyph.cluster.clone()))
                    .unwrap_or_default(),
            })
    }
}
