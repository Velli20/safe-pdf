//! State shared by everything that draws into a document.

use pdf_font::FontSource;
use pdf_font_embedding::{Direction, EmbeddedFont, FontSet, ShapedText};
use pdf_graphics::{Size, rect::Rect, transform::Transform};
use pdf_image::ImageXObject;
use pdf_object_reader::object_variant::ObjectVariant;
use pdf_object_writer::{DictionaryEncoder, ObjectRef, ObjectStore, ToPdfEntries};
use pdf_resources::form::{FormAttributes, FormXObject, TransparencyGroup};
use pdf_structure::{StructureElementId, StructureTree};

use crate::{
    annotation_object::AnnotationObject, content_builder::ContentBuilder,
    content_canvas::ContentCanvas, drawn_content::DrawnContent, error::WriteResult,
    new_text_font::NewTextFont, page::Page, pattern::TilingPattern,
    resource_builder::ResourceBuilder,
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
    /// The fonts chosen for new text, if the document is only changed to find out which ones are.
    pub(crate) font_log: Option<Vec<NewTextFont>>,
}

impl DocumentAssets {
    /// Creates empty assets that store their objects in `objects`.
    #[must_use]
    pub(crate) fn new(objects: ObjectStore) -> Self {
        Self {
            objects,
            fonts: FontSet::default(),
            structure: StructureTree::default(),
            font_log: None,
        }
    }

    /// Makes `annotation`, which is on `page`, content of the structure element `element`.
    ///
    /// An `element` that is not one of this document makes saving it fail.
    pub fn attach_annotation(
        &mut self,
        element: StructureElementId,
        annotation: ObjectRef<AnnotationObject>,
        page: ObjectRef<Page>,
    ) {
        self.structure
            .attach_annotation(element, annotation.id(), page.id());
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

    /// Shapes `text`, all of which runs in `direction`.
    ///
    /// # Errors
    /// Fails when `font` is not one of this document or the text is too long.
    pub(crate) fn shape_directed(
        &self,
        font: ObjectRef<EmbeddedFont>,
        size: f32,
        text: &str,
        direction: Direction,
    ) -> WriteResult<ShapedText> {
        Ok(self.fonts.shape_run(font, size, text, Some(direction))?)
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

    /// Finishes `content`, which uses `resources`, with what `draw` draws after it. When that
    /// fails, the structure tree forgets what was tagged.
    ///
    /// # Errors
    /// Propagates the failure of `draw`, and fails when an operand cannot be written.
    pub(crate) fn draw_content(
        &mut self,
        mut content: ContentBuilder,
        mut resources: ResourceBuilder,
        draw: impl FnOnce(&mut ContentCanvas<'_>) -> WriteResult<()>,
    ) -> WriteResult<DrawnContent> {
        let drawn = draw(&mut ContentCanvas::new(self, &mut content, &mut resources));
        match drawn.and_then(|()| content.encode()) {
            Ok(operators) => Ok(DrawnContent {
                operators: operators.into(),
                resources,
            }),
            Err(error) => {
                self.structure.forget_marked(content.marked());
                Err(error)
            }
        }
    }

    /// Adds a form XObject that draws `content`.
    ///
    /// # Errors
    /// Fails when an attribute cannot be written or no object numbers are left.
    pub(crate) fn add_form(
        &mut self,
        attributes: &FormAttributes,
        content: &DrawnContent,
    ) -> WriteResult<ObjectRef<FormXObject>> {
        let mut dictionary = DictionaryEncoder::new(&mut self.objects);
        dictionary.name(b"Type", b"XObject");
        dictionary.name(b"Subtype", b"Form");
        attributes.describe(&mut dictionary)?;
        let form = content.to_stream(dictionary)?;
        let id = self.objects.allocate()?;
        self.objects.replace(id, form);
        Ok(ObjectRef::from_id(id))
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
        let content =
            self.draw_content(ContentBuilder::default(), ResourceBuilder::default(), draw)?;
        let attributes = FormAttributes {
            bbox: Some(bounds),
            matrix: Transform::identity(),
            group,
        };
        self.add_form(&attributes, &content)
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
        let content =
            self.draw_content(ContentBuilder::default(), ResourceBuilder::default(), draw)?;
        let added = self.objects.add(&TilingPattern {
            cell,
            step,
            matrix,
            content,
        })?;
        Ok(added)
    }
}
