//! Creation of new documents.

use std::io;

use pdf_annotation_core::{
    fields::{FieldId, NewField},
    models::NewAnnotation,
    pdf_data::ExplicitDestination,
};
use pdf_encryption::EntropySource;
use pdf_font::FontSource;
use pdf_graphics::{Size, rect::Rect, transform::Transform};
use pdf_resources::form::TransparencyGroup;

use crate::{
    annotation_encoding::AnnotationObject,
    attachment::Attachment,
    catalog::Catalog,
    content_canvas::ContentCanvas,
    destination::NamedDestination,
    document_assets::DocumentAssets,
    error::WriteResult,
    file_writer::{FileRevision, FileWriter},
    font::EmbeddedFont,
    form_xobject::FormXObject,
    interactive_form::InteractiveFormBuilder,
    layer::Layer,
    metadata::DocumentMetadata,
    name_tree::NameTree,
    object_ref::ObjectRef,
    outline::Outline,
    output_intent::OutputIntent,
    page::{Page, PageSetup},
    pattern::TilingPattern,
    save_options::SaveOptions,
    signature::SignatureRequest,
};

/// Builds a new document.
#[derive(Default)]
pub struct DocumentBuilder {
    /// The objects, fonts and structure.
    assets: DocumentAssets,
    /// The drawn pages. They are written on saving, since annotations can still be added.
    pages: Vec<BuiltPage>,
    /// What the document says about itself.
    metadata: DocumentMetadata,
    /// The bookmarks.
    outline: Outline,
    /// The form.
    form: InteractiveFormBuilder,
    /// The destinations links can name.
    destinations: NameTree<NamedDestination>,
    /// The embedded files.
    attachments: NameTree<Attachment>,
    /// The layers.
    layers: Vec<ObjectRef<Layer>>,
    /// The output conditions.
    output_intents: Vec<ObjectRef<OutputIntent>>,
}

/// A drawn page with the object reserved for it.
struct BuiltPage {
    /// The object it will be written as.
    reference: ObjectRef<Page>,
    /// The page.
    page: Page,
}

impl DocumentBuilder {
    /// Creates an empty document described by `metadata`.
    #[must_use]
    pub fn new(metadata: DocumentMetadata) -> Self {
        Self {
            metadata,
            ..Self::default()
        }
    }

    /// The document's objects, fonts and structure. Images, gradients and other resources
    /// are added to its object store.
    pub fn assets(&mut self) -> &mut DocumentAssets {
        &mut self.assets
    }

    /// Embeds a font.
    ///
    /// # Errors
    /// Fails when the program cannot be loaded.
    pub fn embed_font(&mut self, source: FontSource) -> WriteResult<ObjectRef<EmbeddedFont>> {
        self.assets.fonts.embed(source, &mut self.assets.objects)
    }

    /// Appends a page with the content `draw` gives it.
    ///
    /// # Errors
    /// Propagates the failure of `draw`.
    pub fn draw_page(
        &mut self,
        setup: PageSetup,
        draw: impl FnOnce(&mut ContentCanvas<'_>) -> WriteResult<()>,
    ) -> WriteResult<ObjectRef<Page>> {
        todo!("reserve the page, draw into a new canvas and keep the page")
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
        todo!("draw into a new canvas and add the form")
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
        todo!("draw into a new canvas and add the pattern")
    }

    /// Adds a layer below the existing ones in the reader's list.
    ///
    /// # Errors
    /// Fails when the document has no object numbers left.
    pub fn add_layer(&mut self, layer: &Layer) -> WriteResult<ObjectRef<Layer>> {
        let layer = self.assets.objects.add(layer)?;
        self.layers.push(layer);
        Ok(layer)
    }

    /// Adds an annotation, such as a link, on top of its page, with a generated appearance.
    ///
    /// # Errors
    /// Fails when its page has not been drawn yet, or the appearance cannot be.
    pub fn add_annotation(
        &mut self,
        annotation: &NewAnnotation,
    ) -> WriteResult<ObjectRef<AnnotationObject>> {
        todo!("generate the appearance and attach the annotation to the page")
    }

    /// Adds a form field. Widget annotations bound to the returned identity display it.
    pub fn add_field(&mut self, field: NewField) -> FieldId {
        todo!("register the field with the form")
    }

    /// Gives a place in the document a name that links can use.
    ///
    /// # Errors
    /// Fails when the document has no object numbers left.
    pub fn name_destination(
        &mut self,
        name: &str,
        destination: ExplicitDestination,
    ) -> WriteResult<()> {
        let destination = self.assets.objects.add(&NamedDestination(destination))?;
        self.destinations
            .entries
            .insert(name.as_bytes().to_vec(), destination);
        Ok(())
    }

    /// Embeds a file, listed under its file name.
    ///
    /// # Errors
    /// Fails when the document has no object numbers left.
    pub fn attach(&mut self, attachment: &Attachment) -> WriteResult<()> {
        let name = attachment.file_name.as_bytes().to_vec();
        let attachment = self.assets.objects.add(attachment)?;
        self.attachments.entries.insert(name, attachment);
        Ok(())
    }

    /// Replaces the bookmarks.
    pub fn set_outline(&mut self, outline: Outline) {
        self.outline = outline;
    }

    /// Declares an output condition the document's colors are meant for.
    ///
    /// # Errors
    /// Fails when the document has no object numbers left.
    pub fn add_output_intent(&mut self, intent: &OutputIntent) -> WriteResult<()> {
        let intent = self.assets.objects.add(intent)?;
        self.output_intents.push(intent);
        Ok(())
    }

    /// Writes the document to `output`.
    ///
    /// # Errors
    /// Fails before writing anything when the document breaks a standard in `options`, and
    /// otherwise when an object cannot be written or `output` fails.
    pub fn save(
        mut self,
        options: &SaveOptions,
        entropy: &mut dyn EntropySource,
        output: impl io::Write,
    ) -> WriteResult<()> {
        let catalog = self.finish(options)?;
        FileWriter::new(FileRevision::Complete(options), entropy).write(
            self.assets.objects,
            catalog,
            output,
        )
    }

    /// Writes the document to `output`, signed.
    ///
    /// # Errors
    /// Fails as [`Self::save`] does, or when the signer does.
    pub fn save_signed(
        mut self,
        options: &SaveOptions,
        request: &SignatureRequest<'_>,
        entropy: &mut dyn EntropySource,
        output: impl io::Write,
    ) -> WriteResult<()> {
        let signature = self.form.add_signature(request, &mut self.assets.objects)?;
        let catalog = self.finish(options)?;
        FileWriter::new(FileRevision::Complete(options), entropy).write_signed(
            self.assets.objects,
            catalog,
            signature.id(),
            request,
            output,
        )
    }

    /// Checks the requested standards, then writes the pages, fonts, structure and document
    /// level objects into the object store.
    fn finish(&mut self, options: &SaveOptions) -> WriteResult<ObjectRef<Catalog>> {
        todo!("check conformance and fill every reserved object")
    }
}
