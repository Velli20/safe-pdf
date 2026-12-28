//! State shared by everything that draws into a document.

use pdf_font::FontSource;
use pdf_font_embedding::{EmbeddedFont, FontSet, ShapedText};
use pdf_graphics::{Size, rect::Rect, transform::Transform};
use pdf_image::ImageXObject;
use pdf_object_reader::object_variant::ObjectVariant;
use pdf_object_writer::{ObjectRef, ObjectStore};
use pdf_resources::form::TransparencyGroup;

use crate::{
    content_canvas::ContentCanvas, drawn_content::DrawnContent, error::WriteResult,
    form_xobject::FormXObject, pattern::TilingPattern, structure_tree::StructureTree,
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

    /// Embeds a font, unless it was embedded before.
    ///
    /// # Errors
    /// Fails when the program cannot be loaded.
    pub fn embed_font(&mut self, source: FontSource) -> WriteResult<ObjectRef<EmbeddedFont>> {
        Ok(self.fonts.embed(source, &mut self.objects)?)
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
        Ok(self.fonts.shape(font, size, text)?)
    }

    /// The size of `image` in pixels, or `None` when it is not an image of this document.
    pub(crate) fn image_size(&self, image: ObjectRef<ImageXObject>) -> Option<Size> {
        let ObjectVariant::Stream(stream) = self.objects.get(image.id().number)? else {
            return None;
        };
        let extent = |key: &[u8]| match stream.dictionary.get(key) {
            Some(ObjectVariant::Integer(extent)) => num_traits::ToPrimitive::to_f32(extent),
            _ => None,
        };
        let size = Size::new(extent(b"Width")?, extent(b"Height")?);
        size.validate().then_some(size)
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
