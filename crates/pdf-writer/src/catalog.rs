//! The root object of a document.

use pdf_object_reader::object_variant::ObjectVariant;

use crate::{
    attachment::Attachment, destination::NamedDestination, encode::ToPdfObject, error::WriteResult,
    interactive_form::InteractiveFormBuilder, layer::Layer, metadata::XmpPacket,
    name_tree::NameTree, object_ref::ObjectRef, object_store::ObjectStore, outline::Outline,
    output_intent::OutputIntent, page_tree::PageTree, structure_tree::StructureTree,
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
    /// The form.
    pub form: Option<ObjectRef<InteractiveFormBuilder>>,
    /// The destinations links can name.
    pub destinations: NameTree<NamedDestination>,
    /// The embedded files.
    pub attachments: NameTree<Attachment>,
    /// The optional-content layers, in the order they are listed to the reader.
    pub layers: Vec<ObjectRef<Layer>>,
    /// The output conditions colors are meant for.
    pub output_intents: Vec<ObjectRef<OutputIntent>>,
}

impl ToPdfObject for Catalog {
    fn to_pdf_object(&self, objects: &mut ObjectStore) -> WriteResult<ObjectVariant> {
        todo!("write the catalog dictionary")
    }
}
