//! Creation of new documents.

use std::{
    collections::{BTreeMap, BTreeSet},
    io,
};

use num_traits::ToPrimitive;
use pdf_annotation_core::{
    fields::{FieldId, NewField},
    models::NewAnnotation,
    pdf_data::ExplicitDestination,
};
use pdf_document_edit::name_tree::NameTree;
use pdf_encryption::EntropySource;
use pdf_font_embedding::EmbeddedFont;
use pdf_object_reader::{object_id::ObjectId, object_variant::ObjectVariant, text_string};
use pdf_object_writer::{ObjectRef, ObjectStore, PdfVersion};
use pdf_optional_content::{Layer, LayerList, PrintStates};
use pdf_standards::ConformanceSubject;

use crate::{
    annotation_builder::AnnotationBuilder,
    annotation_object::AnnotationObject,
    attachment::Attachment,
    catalog::Catalog,
    content_builder::ContentBuilder,
    content_canvas::ContentCanvas,
    document_assets::DocumentAssets,
    error::{WriteError, WriteResult},
    file_writer::{DocumentRoots, FileRevision, FileWriter, Signing},
    interactive_form::InteractiveFormBuilder,
    marked_page::MarkedPage,
    metadata::DocumentMetadata,
    outline::Outline,
    output_intent::OutputIntent,
    page::{Page, PageSetup},
    page_tree::PageTree,
    resource_builder::ResourceBuilder,
    save_options::SaveOptions,
    signature::{SignatureRequest, Signer},
    signature_placeholder::PreparedSignature,
    structure_root::{StructureRoot, WrittenStructure},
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
    destinations: NameTree<ExplicitDestination>,
    /// The embedded files.
    attachments: NameTree<Attachment>,
    /// The layers.
    layers: LayerList,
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
    /// The objects.
    objects: ObjectStore,
    /// What the trailer refers to.
    roots: DocumentRoots,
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

    /// The document's objects, fonts and structure. Fonts, forms and patterns are added here,
    /// and images, gradients and other resources to its object store.
    pub fn assets(&mut self) -> &mut DocumentAssets {
        &mut self.assets
    }

    /// The number of pages drawn so far.
    pub(crate) fn page_count(&self) -> usize {
        self.pages.len()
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
        let content = ContentBuilder::new(Some(marked_page));
        let resources = ResourceBuilder::default();
        let content = self.assets.draw_content(content, resources, draw)?;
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

    /// Adds a layer below the existing ones in the reader's list.
    ///
    /// # Errors
    /// Fails when the document has no object numbers left.
    pub fn add_layer(&mut self, layer: &Layer) -> WriteResult<ObjectRef<Layer>> {
        Ok(self.layers.add(layer, &mut self.assets.objects)?)
    }

    /// Adds an annotation, such as a link, on top of its page, with a generated appearance.
    ///
    /// Its flags are written as they are: without
    /// [`PRINT`](pdf_annotation_core::metadata::AnnotationFlags::PRINT), it is not printed.
    /// `font` draws the text of free text, stamps and form fields; other annotations need
    /// none. A popup names its parent by the id of the reference this returned for it,
    /// converted into an [`AnnotationId`](pdf_annotation_core::models::AnnotationId).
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
        let destination = self.assets.objects.add(&destination)?;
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
        self,
        options: &SaveOptions,
        entropy: &mut dyn EntropySource,
        output: impl io::Write,
    ) -> WriteResult<()> {
        let FinishedDocument { objects, roots } = self.finish(options)?;
        FileWriter::new(FileRevision::Complete(options), entropy).write(objects, roots, output)
    }

    /// Writes the document to `output`, signed by `signer`.
    ///
    /// # Errors
    /// Fails as [`Self::prepare_signature`] does, or when `signer` or `output` does.
    pub fn save_signed(
        self,
        options: &SaveOptions,
        request: &SignatureRequest,
        signer: &dyn Signer,
        entropy: &mut dyn EntropySource,
        mut output: impl io::Write,
    ) -> WriteResult<()> {
        let reserved_len = signer.max_signature_len();
        let prepared = self.prepare_signature(options, request, reserved_len, entropy)?;
        output.write_all(&prepared.sign(signer)?)?;
        output.flush()?;
        Ok(())
    }

    /// Writes the document to memory, with room for a signature of `reserved_len` bytes over all
    /// of it, which the host makes afterwards.
    ///
    /// # Errors
    /// Fails as [`Self::save`] does, when the document has no pages, or when another field has
    /// the name of the signature field.
    pub fn prepare_signature(
        mut self,
        options: &SaveOptions,
        request: &SignatureRequest,
        reserved_len: usize,
        entropy: &mut dyn EntropySource,
    ) -> WriteResult<PreparedSignature> {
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
        let signing = Signing {
            object: field.signature,
            reserved_len,
        };
        let FinishedDocument { objects, roots } = self.finish(options)?;
        FileWriter::new(FileRevision::Complete(options), entropy).prepare(objects, roots, signing)
    }

    /// Writes the pages, fonts, structure and document level objects into the object store,
    /// then checks them against the requested standards.
    fn finish(mut self, options: &SaveOptions) -> WriteResult<FinishedDocument> {
        let pages = self.write_pages()?;
        let metadata = self.write_metadata(options)?;
        let objects = &mut self.assets.objects;
        let outline = self.outline.write(objects)?;
        // Before the structure, which adds an entry to the widget of the signature.
        let form = self.form.write(objects)?;
        let structure = self.write_structure(options.version)?;

        // PDF/A does not allow declaring them.
        let print_states = if options.conformance.is_empty() {
            PrintStates::Always
        } else {
            PrintStates::WhenDifferent
        };
        let catalog = self.assets.objects.add(&Catalog {
            pages,
            metadata,
            language: self.metadata.language.clone(),
            outline,
            structure: structure.as_ref().map(|structure| structure.root),
            shows_title: options.conformance.iter().any(|it| it.is_accessible()),
            form,
            certification: self.certification,
            destinations: self.destinations,
            attachments: self.attachments,
            layers: self.layers.into_properties(print_states),
            output_intents: self.output_intents,
        })?;
        let issues = ConformanceSubject {
            objects: &self.assets.objects,
            fonts: &self.assets.fonts,
            structure: &self.assets.structure,
            elements: &structure.map_or(Vec::new(), |structure| structure.elements),
            catalog: catalog.id(),
            title: self.metadata.title.as_deref(),
            language: self.metadata.language.as_deref(),
            version: options.version,
            is_encrypted: options.encryption.is_some(),
        }
        .check(&options.conformance);
        if !issues.is_empty() {
            return Err(WriteError::Conformance(issues));
        }
        Ok(FinishedDocument {
            objects: self.assets.objects,
            roots: DocumentRoots {
                catalog,
                information: None,
            },
        })
    }

    /// Writes the annotations, the pages with their tree, and the fonts they use.
    fn write_pages(&mut self) -> WriteResult<ObjectRef<PageTree>> {
        let page_tree = self.reserve_page_tree()?;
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
        let pages = self.pages.iter().map(|built| built.reference).collect();
        objects.fill(page_tree, &PageTree { pages })?;
        self.assets.fonts.finish(objects)?;
        Ok(page_tree)
    }

    /// Writes the metadata, unless there is none and no standard asks for it.
    fn write_metadata(
        &mut self,
        options: &SaveOptions,
    ) -> WriteResult<Option<ObjectRef<XmpPacket>>> {
        if self.metadata == DocumentMetadata::default() && options.conformance.is_empty() {
            return Ok(None);
        }
        let packet = XmpPacket::new(&self.metadata, &options.conformance);
        Ok(Some(self.assets.objects.add(&packet)?))
    }

    /// Writes the logical structure in terms of the types of `version`, if there is any.
    fn write_structure(&mut self, version: PdfVersion) -> WriteResult<Option<WrittenStructure>> {
        let DocumentAssets {
            objects, structure, ..
        } = &mut self.assets;
        if structure.is_empty() {
            return Ok(None);
        }
        let root = StructureRoot::new(structure, version, objects)?;
        Ok(Some(root.write(structure, objects)?))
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
