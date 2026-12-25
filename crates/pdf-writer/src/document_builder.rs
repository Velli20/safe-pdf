//! Creation of new documents.

use std::{io, mem};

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
    conformance::ConformanceSubject,
    content_canvas::ContentCanvas,
    destination::NamedDestination,
    document_assets::DocumentAssets,
    drawn_content::DrawnContent,
    error::{WriteError, WriteResult},
    file_writer::{DocumentRoots, FileRevision, FileWriter},
    font::EmbeddedFont,
    form_xobject::FormXObject,
    interactive_form::InteractiveFormBuilder,
    layer::{Layer, OptionalContent},
    metadata::{DocumentMetadata, XmpPacket},
    name_tree::NameTree,
    object_ref::ObjectRef,
    outline::Outline,
    output_intent::OutputIntent,
    page::{Page, PageSetup},
    page_tree::PageTree,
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
    /// The object reserved for the page tree, once a page or saving needs it.
    page_tree: Option<ObjectRef<PageTree>>,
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
    layers: OptionalContent,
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
        let content = DrawnContent::draw(&mut self.assets, draw)?;
        let parent = self.reserve_page_tree()?;
        // Reserved last: after a failed drawing nothing would fill it.
        let reference = self.assets.objects.reserve()?;
        self.pages.push(BuiltPage {
            reference,
            page: Page {
                setup,
                parent,
                content,
                annotations: Vec::new(),
            },
        });
        Ok(reference)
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
        let content = DrawnContent::draw(&mut self.assets, draw)?;
        self.assets.objects.add(&FormXObject {
            bounds,
            group,
            content,
        })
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
        let content = DrawnContent::draw(&mut self.assets, draw)?;
        self.assets.objects.add(&TilingPattern {
            cell,
            step,
            matrix,
            content,
        })
    }

    /// Adds a layer below the existing ones in the reader's list.
    ///
    /// # Errors
    /// Fails when the document has no object numbers left.
    pub fn add_layer(&mut self, layer: &Layer) -> WriteResult<ObjectRef<Layer>> {
        self.layers.add(layer, &mut self.assets.objects)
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
        let roots = self.finish(options)?;
        FileWriter::new(FileRevision::Complete(options), entropy).write(
            self.assets.objects,
            roots,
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
        let roots = self.finish(options)?;
        FileWriter::new(FileRevision::Complete(options), entropy).write_signed(
            self.assets.objects,
            roots,
            signature.id(),
            request,
            output,
        )
    }

    /// Checks the requested standards, then writes the pages, fonts, structure and document
    /// level objects into the object store.
    fn finish(&mut self, options: &SaveOptions) -> WriteResult<DocumentRoots> {
        self.check_conformance(options)?;

        let pages = self.reserve_page_tree()?;
        let objects = &mut self.assets.objects;
        for built in &self.pages {
            objects.fill(built.reference, &built.page)?;
        }
        let page_tree = PageTree {
            pages: self.pages.iter().map(|built| built.reference).collect(),
        };
        objects.fill(pages, &page_tree)?;
        mem::take(&mut self.assets.fonts).finish(objects)?;

        let described =
            self.metadata != DocumentMetadata::default() || !options.conformance.is_empty();
        let metadata = described
            .then(|| objects.add(&XmpPacket::new(&self.metadata, &options.conformance)))
            .transpose()?;
        let outline = (!self.outline.items.is_empty())
            .then(|| objects.add(&self.outline))
            .transpose()?;
        let structure = (!self.assets.structure.is_empty())
            .then(|| objects.add(&self.assets.structure))
            .transpose()?;
        let form = (!self.form.is_empty())
            .then(|| objects.add(&self.form))
            .transpose()?;
        let catalog = objects.add(&Catalog {
            pages,
            metadata,
            language: self.metadata.language.clone(),
            outline,
            structure,
            form,
            destinations: mem::take(&mut self.destinations),
            attachments: mem::take(&mut self.attachments),
            layers: mem::take(&mut self.layers),
            output_intents: mem::take(&mut self.output_intents),
        })?;
        Ok(DocumentRoots {
            catalog,
            information: None,
        })
    }

    /// Fails when the document breaks a standard `options` ask for.
    fn check_conformance(&self, options: &SaveOptions) -> WriteResult<()> {
        if options.conformance.is_empty() {
            return Ok(());
        }
        let subject = ConformanceSubject {
            assets: &self.assets,
            metadata: &self.metadata,
            output_intents: &self.output_intents,
            options,
        };
        let issues = subject.issues();
        if issues.is_empty() {
            return Ok(());
        }
        Err(WriteError::Conformance(issues))
    }

    /// The page tree's object, reserved on first use.
    fn reserve_page_tree(&mut self) -> WriteResult<ObjectRef<PageTree>> {
        if let Some(page_tree) = self.page_tree {
            return Ok(page_tree);
        }
        let page_tree = self.assets.objects.reserve()?;
        self.page_tree = Some(page_tree);
        Ok(page_tree)
    }
}
