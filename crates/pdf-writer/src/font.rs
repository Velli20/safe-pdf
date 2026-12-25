//! Embedded fonts and the text shaped with them.

use std::{collections::BTreeMap, ops::Range, sync::Arc};

use pdf_cmap::UnicodeSequence;
use pdf_font::{FontFace, FontSource, GlyphId};
use pdf_graphics::point::Point;
use pdf_object_reader::{object_id::ObjectId, object_variant::ObjectVariant};

use crate::{
    encode::ToPdfObject,
    error::WriteResult,
    object_ref::ObjectRef,
    object_store::ObjectStore,
    resource_builder::{Resource, ResourceCategory},
};

/// A font embedded in the document as a Type 0 font with glyph-index codes, which can show
/// every glyph of the program.
pub struct EmbeddedFont {
    /// The font program.
    source: FontSource,
    /// The loaded program, for metrics and glyph lookup.
    face: Arc<dyn FontFace>,
    /// The glyphs drawn so far.
    usage: GlyphUsage,
}

/// The glyphs of a font the document draws, each with the text it stands for.
///
/// Subsetting keeps these glyphs, and the text becomes the `/ToUnicode` map.
#[derive(Debug, Clone, Default)]
pub struct GlyphUsage {
    /// The text of each used glyph.
    pub glyphs: BTreeMap<GlyphId, UnicodeSequence>,
}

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

impl ShapedText {
    /// The distance from the start of the text to its end.
    #[must_use]
    pub fn width(&self) -> f32 {
        self.glyphs.iter().map(|glyph| glyph.advance).sum()
    }
}

/// The fonts of a document.
#[derive(Default)]
pub struct FontSet {
    /// The fonts by the object each will be written as.
    fonts: BTreeMap<ObjectId, EmbeddedFont>,
}

impl FontSet {
    /// Loads a font program to embed.
    ///
    /// # Errors
    /// Fails when the program cannot be loaded, or its license bits forbid embedding.
    pub fn embed(
        &mut self,
        source: FontSource,
        objects: &mut ObjectStore,
    ) -> WriteResult<ObjectRef<EmbeddedFont>> {
        todo!("load the face through pdf-font's registry and reserve its object")
    }

    /// Shapes `text`, applying the font's kerning, ligatures and script rules.
    ///
    /// # Errors
    /// Fails when `font` is not in this set or its program cannot be evaluated.
    pub fn shape(
        &self,
        font: ObjectRef<EmbeddedFont>,
        size: f32,
        text: &str,
    ) -> WriteResult<ShapedText> {
        todo!("shape the text")
    }

    /// Marks the glyphs of `text` as used.
    ///
    /// # Errors
    /// Fails when the text's font is not in this set.
    pub fn record_usage(&mut self, text: &ShapedText) -> WriteResult<()> {
        todo!("add each glyph with the text of its cluster")
    }

    /// Writes every font, subset to the glyphs used.
    ///
    /// # Errors
    /// Fails when a program cannot be subset.
    pub fn finish(self, objects: &mut ObjectStore) -> WriteResult<()> {
        for (id, font) in &self.fonts {
            objects.fill(ObjectRef::from_id(*id), font)?;
        }
        Ok(())
    }
}

impl Resource for EmbeddedFont {
    const CATEGORY: ResourceCategory = ResourceCategory::Font;
}

impl ToPdfObject for EmbeddedFont {
    fn to_pdf_object(&self, objects: &mut ObjectStore) -> WriteResult<ObjectVariant> {
        todo!("write the Type 0 font, its CIDFont, descriptor, subset program and /ToUnicode")
    }
}
