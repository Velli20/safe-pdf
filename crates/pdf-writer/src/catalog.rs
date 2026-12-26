//! The root object of a document.

use pdf_object_reader::{
    dictionary::Dictionary, object_id::ObjectId, object_variant::ObjectVariant,
};

use crate::{
    attachment::Attachment,
    destination::NamedDestination,
    dictionary_encoder::DictionaryEncoder,
    error::WriteResult,
    interactive_form::InteractiveFormBuilder,
    layer::OptionalContent,
    name_tree::NameTree,
    object_ref::ObjectRef,
    object_store::ObjectStore,
    outline::Outline,
    output_intent::OutputIntent,
    page_tree::PageTree,
    structure_tree::StructureTree,
    to_pdf_object::{TextString, ToPdfObject},
    xmp_packet::XmpPacket,
};

/// The document catalog, assembled when the document is saved.
#[derive(Debug, Clone)]
pub struct Catalog {
    /// The pages.
    pub pages: ObjectRef<PageTree>,
    /// The metadata stream.
    pub metadata: Option<ObjectRef<XmpPacket>>,
    /// The document's natural language, such as `en-US`.
    pub language: Option<String>,
    /// The bookmarks.
    pub outline: Option<ObjectRef<Outline>>,
    /// The logical structure; its presence marks the document as tagged.
    pub structure: Option<ObjectRef<StructureTree>>,
    /// Whether viewers show the title instead of the file name.
    pub shows_title: bool,
    /// The form.
    pub form: Option<ObjectRef<InteractiveFormBuilder>>,
    /// The signature that restricts later changes.
    pub certification: Option<ObjectId>,
    /// The destinations links can name.
    pub destinations: NameTree<NamedDestination>,
    /// The embedded files.
    pub attachments: NameTree<Attachment>,
    /// The optional-content layers.
    pub layers: OptionalContent,
    /// The output conditions colors are meant for.
    pub output_intents: Vec<ObjectRef<OutputIntent>>,
}

impl ToPdfObject for Catalog {
    fn to_pdf_object(&self, objects: &mut ObjectStore) -> WriteResult<ObjectVariant> {
        let mut names = DictionaryEncoder::new(objects);
        if !self.destinations.is_empty() {
            names.entry(b"Dests", &self.destinations)?;
        }
        if !self.attachments.is_empty() {
            names.entry(b"EmbeddedFiles", &self.attachments)?;
        }
        let names = names.finish();

        let mut dictionary = DictionaryEncoder::new(objects);
        dictionary.name(b"Type", b"Catalog");
        dictionary.entry(b"Pages", &self.pages)?;
        dictionary.optional(b"Metadata", self.metadata.as_ref())?;
        dictionary.optional(b"Lang", self.language.as_deref().map(TextString).as_ref())?;
        if self.shows_title {
            let preferences =
                Dictionary::from_entries([(b"DisplayDocTitle", ObjectVariant::Boolean(true))]);
            dictionary.object(b"ViewerPreferences", ObjectVariant::Dictionary(preferences));
        }
        dictionary.optional(b"Outlines", self.outline.as_ref())?;
        dictionary.optional(b"AcroForm", self.form.as_ref())?;
        if let Some(signature) = self.certification {
            let permissions =
                Dictionary::from_entries([(b"DocMDP", ObjectVariant::Reference(signature))]);
            dictionary.object(b"Perms", ObjectVariant::Dictionary(permissions));
        }
        if let Some(structure) = &self.structure {
            dictionary.entry(b"StructTreeRoot", structure)?;
            let marked = Dictionary::from_entries([(b"Marked", ObjectVariant::Boolean(true))]);
            dictionary.object(b"MarkInfo", ObjectVariant::Dictionary(marked));
        }
        if !self.destinations.is_empty() || !self.attachments.is_empty() {
            dictionary.object(b"Names", names);
        }
        if !self.attachments.is_empty() {
            let files: Vec<_> = self.attachments.entries.values().copied().collect();
            dictionary.entry(b"AF", files.as_slice())?;
        }
        if !self.layers.is_empty() {
            dictionary.entry(b"OCProperties", &self.layers)?;
        }
        if !self.output_intents.is_empty() {
            dictionary.entry(b"OutputIntents", self.output_intents.as_slice())?;
        }
        Ok(dictionary.finish())
    }
}
