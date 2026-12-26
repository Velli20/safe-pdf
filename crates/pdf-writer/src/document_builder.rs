//! Creation of new documents.

use std::{
    collections::{BTreeMap, BTreeSet},
    io, mem,
};

use num_traits::ToPrimitive;
use pdf_annotation_core::{
    fields::{FieldId, NewField},
    models::NewAnnotation,
    pdf_data::ExplicitDestination,
};
use pdf_encryption::EntropySource;
use pdf_font::FontSource;
use pdf_graphics::{Size, rect::Rect, transform::Transform};
use pdf_object_reader::{object_id::ObjectId, object_variant::ObjectVariant, text_string};
use pdf_resources::form::TransparencyGroup;

use crate::{
    annotation_builder::AnnotationBuilder,
    annotation_object::AnnotationObject,
    attachment::Attachment,
    catalog::Catalog,
    conformance_check::ConformanceSubject,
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
    marked_page::MarkedPage,
    metadata::DocumentMetadata,
    name_tree::NameTree,
    object_ref::ObjectRef,
    outline::Outline,
    output_intent::OutputIntent,
    page::{Page, PageSetup},
    page_tree::PageTree,
    pattern::TilingPattern,
    resource_builder::ResourceBuilder,
    save_options::SaveOptions,
    signature::SignatureRequest,
    structure_root::StructureRoot,
    xmp_packet::XmpPacket,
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
    /// The annotations of all pages, by the object each will be written as. A popup still
    /// changes the annotation it belongs to.
    annotations: BTreeMap<ObjectId, AnnotationObject>,
    /// The form.
    form: InteractiveFormBuilder,
    /// The signature that restricts later changes.
    certification: Option<ObjectId>,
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

/// A document whose objects are complete.
struct FinishedDocument {
    /// What the trailer refers to.
    roots: DocumentRoots,
    /// The objects of the structure elements, indexed by the identity of each.
    structure_elements: Vec<ObjectId>,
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

    /// The number of pages drawn so far.
    pub(crate) fn page_count(&self) -> usize {
        self.pages.len()
    }

    /// Embeds a font.
    ///
    /// # Errors
    /// Fails when the program cannot be loaded.
    pub fn embed_font(&mut self, source: FontSource) -> WriteResult<ObjectRef<EmbeddedFont>> {
        self.assets.embed_font(source)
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
        // Not reserved: after a failed drawing nothing would fill it.
        let reference = ObjectRef::from_id(self.assets.objects.allocate()?);
        let marked_page = MarkedPage::new(reference, BTreeSet::new());
        let resources = ResourceBuilder::default();
        let content = DrawnContent::draw_on_page(marked_page, resources, &mut self.assets, draw)?;
        let parent = self.reserve_page_tree()?;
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
        self.assets.draw_form(bounds, group, draw)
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
        self.assets.draw_pattern(cell, step, matrix, draw)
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
    /// Its flags are written as they are: without
    /// [`PRINT`](pdf_annotation_core::metadata::AnnotationFlags::PRINT), it is not printed.
    /// `font` draws the text of free text, stamps and form fields; other annotations need
    /// none. A popup names its parent by the reference this returned for it, converted into
    /// an [`AnnotationId`](pdf_annotation_core::models::AnnotationId).
    ///
    /// # Errors
    /// Fails when the annotation is invalid, its page has not been drawn yet, its field or
    /// parent does not exist, or it shows text and there is no `font`.
    pub fn add_annotation(
        &mut self,
        annotation: &NewAnnotation,
        font: Option<ObjectRef<EmbeddedFont>>,
    ) -> WriteResult<ObjectRef<AnnotationObject>> {
        let index = annotation.page.0.to_usize().unwrap_or(usize::MAX);
        let built = self
            .pages
            .get_mut(index)
            .ok_or(WriteError::PageOutOfRange(index))?;
        let reference = AnnotationBuilder {
            page: built.reference,
            font,
            form: &mut self.form,
            annotations: &mut self.annotations,
            assets: &mut self.assets,
        }
        .add(annotation)?;
        built.page.annotations.push(reference);
        Ok(reference)
    }

    /// Adds a form field. Widget annotations bound to the returned identity display it.
    ///
    /// Periods in its name divide it into groups, such as `address.city`. The value of a
    /// password field is left out of the file.
    ///
    /// # Errors
    /// Fails when the field is invalid, or its name is, or belongs to another field.
    pub fn add_field(&mut self, field: NewField) -> WriteResult<FieldId> {
        self.form.add(field, &mut self.assets.objects)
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
        let name = text_string::encode(&attachment.file_name);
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
    /// Fails as [`Self::save`] does, when the signer does, when the document has no pages, or
    /// when another field has the name of the signature field.
    pub fn save_signed(
        mut self,
        options: &SaveOptions,
        request: &SignatureRequest<'_>,
        entropy: &mut dyn EntropySource,
        output: impl io::Write,
    ) -> WriteResult<()> {
        let first = self
            .pages
            .first_mut()
            .ok_or(WriteError::PageOutOfRange(0))?;
        let objects = &mut self.assets.objects;
        let field = self.form.add_signature(request, first.reference, objects)?;
        first.page.annotations.push(field.widget);
        if !self.assets.structure.is_empty() {
            field.tag(&mut self.assets.structure);
        }
        self.certification = request.certification.map(|_| field.signature);
        let roots = self.finish(options)?;
        FileWriter::new(FileRevision::Complete(options), entropy).write_signed(
            self.assets.objects,
            roots,
            field.signature,
            request.signer,
            output,
        )
    }

    /// Writes the pages, fonts, structure and document level objects into the object store,
    /// then checks them against the requested standards.
    fn finish(&mut self, options: &SaveOptions) -> WriteResult<DocumentRoots> {
        let pages = self.reserve_page_tree()?;
        let objects = &mut self.assets.objects;
        for (reference, annotation) in &self.annotations {
            objects.define(*reference, annotation)?;
        }
        for built in &self.pages {
            objects.fill(built.reference, &built.page)?;
            if !self.assets.structure.is_empty() {
                // Makes the tab key follow the logical structure.
                let order = ObjectVariant::name_from_bytes(b"S");
                objects.insert_entry(built.reference.id(), b"Tabs", order)?;
            }
        }
        let page_tree = PageTree {
            pages: self.pages.iter().map(|built| built.reference).collect(),
        };
        objects.fill(pages, &page_tree)?;
        self.assets.fonts.finish(objects)?;

        let described =
            self.metadata != DocumentMetadata::default() || !options.conformance.is_empty();
        let metadata = described
            .then(|| objects.add(&XmpPacket::new(&self.metadata, &options.conformance)))
            .transpose()?;
        let outline = (!self.outline.items.is_empty())
            .then(|| self.outline.write(objects))
            .transpose()?;
        // Before the structure, which adds an entry to the widget of the signature.
        let form = (!self.form.is_empty())
            .then(|| self.form.write(objects))
            .transpose()?;
        let structure = (!self.assets.structure.is_empty())
            .then(|| {
                let tree = &self.assets.structure;
                StructureRoot::new(tree, options.version, objects)?.write(tree, objects)
            })
            .transpose()?;
        self.layers.omits_print_states = !options.conformance.is_empty();
        let catalog = objects.add(&Catalog {
            pages,
            metadata,
            language: self.metadata.language.clone(),
            outline,
            structure: structure.as_ref().map(|structure| structure.root),
            shows_title: options.conformance.iter().any(|it| it.is_accessible()),
            form,
            certification: self.certification,
            destinations: mem::take(&mut self.destinations),
            attachments: mem::take(&mut self.attachments),
            layers: mem::take(&mut self.layers),
            output_intents: mem::take(&mut self.output_intents),
        })?;
        let roots = DocumentRoots {
            catalog,
            information: None,
        };
        let finished = FinishedDocument {
            roots,
            structure_elements: structure.map_or(Vec::new(), |structure| structure.elements),
        };
        self.check_conformance(&finished, options)?;
        Ok(roots)
    }

    /// Fails when the finished document breaks a standard `options` ask for.
    fn check_conformance(
        &self,
        finished: &FinishedDocument,
        options: &SaveOptions,
    ) -> WriteResult<()> {
        let subject = ConformanceSubject {
            assets: &self.assets,
            metadata: &self.metadata,
            catalog: finished.roots.catalog,
            elements: &finished.structure_elements,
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
