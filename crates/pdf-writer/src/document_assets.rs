//! State shared by everything that draws into a document.

use pdf_font::FontSource;
use pdf_graphics::{Size, rect::Rect, transform::Transform};
use pdf_resources::form::TransparencyGroup;

use crate::{
    content_canvas::ContentCanvas,
    drawn_content::DrawnContent,
    error::WriteResult,
    font::{EmbeddedFont, FontSet},
    form_xobject::FormXObject,
    object_ref::ObjectRef,
    object_store::ObjectStore,
    pattern::TilingPattern,
    shaped_text::ShapedText,
    structure_tree::StructureTree,
};

/// The objects, fonts and logical structure of a document under construction, whether it is
/// new or edited.
#[derive(Clone, Default)]
pub struct DocumentAssets {
    /// The indirect objects.
    pub objects: ObjectStore,
    /// The embedded fonts, which are written last, once their used glyphs are known.
    pub fonts: FontSet,
    /// The logical structure.
    pub structure: StructureTree,
}

impl DocumentAssets {
    /// Creates empty assets that store their objects in `objects`.
    #[must_use]
    pub(crate) fn new(objects: ObjectStore) -> Self {
        Self {
            objects,
            fonts: FontSet::default(),
            structure: StructureTree::default(),
        }
    }

    /// Embeds a font.
    ///
    /// # Errors
    /// Fails when the program cannot be loaded.
    pub fn embed_font(&mut self, source: FontSource) -> WriteResult<ObjectRef<EmbeddedFont>> {
        self.fonts.embed(source, &mut self.objects)
    }

    /// Shapes `text`, applying the font's kerning, ligatures and script rules. All of it
    /// must run in one direction, which its script decides.
    ///
    /// # Errors
    /// Fails when `font` is not one of this document or the text is too long.
    pub fn shape(
        &self,
        font: ObjectRef<EmbeddedFont>,
        size: f32,
        text: &str,
    ) -> WriteResult<ShapedText> {
        self.fonts.shape(font, size, text)
    }

    /// Creates reusable content with the bounds `bounds`, composited as `group` if there is
    /// one.
    ///
    /// # Errors
    /// Propagates the failure of `draw`.
    pub fn draw_form(
        &mut self,
        bounds: Rect,
        group: Option<TransparencyGroup>,
        draw: impl FnOnce(&mut ContentCanvas<'_>) -> WriteResult<()>,
    ) -> WriteResult<ObjectRef<FormXObject>> {
        let content = DrawnContent::draw(self, draw)?;
        let added = self.objects.add(&FormXObject {
            bounds,
            group,
            content,
        })?;
        Ok(added)
    }

    /// Creates a pattern repeating the tile `cell` every `step`.
    ///
    /// # Errors
    /// Propagates the failure of `draw`.
    pub fn draw_pattern(
        &mut self,
        cell: Rect,
        step: Size,
        matrix: Transform,
        draw: impl FnOnce(&mut ContentCanvas<'_>) -> WriteResult<()>,
    ) -> WriteResult<ObjectRef<TilingPattern>> {
        let content = DrawnContent::draw(self, draw)?;
        let added = self.objects.add(&TilingPattern {
            cell,
            step,
            matrix,
            content,
        })?;
        Ok(added)
    }
}
