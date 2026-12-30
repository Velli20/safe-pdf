//! The page tree of an existing document as it is stored.

use pdf_object_reader::{
    ArrayContext, FromPdfObject, ObjectAccess, ObjectContext, ObjectReadError, ReadResult,
    dictionary::Dictionary, object_id::ObjectId, pdf_array::PdfArray, pdf_name::PdfName,
};

/// A page or an intermediate node, with every entry it has.
///
/// Nodes are told apart, and cycles left out, as they are when a document is opened. Pages
/// are therefore in the order of [`PdfDocument::pages`](pdf_document::document::PdfDocument).
pub(crate) struct SourceNode {
    /// The entries.
    pub(crate) dictionary: Dictionary,
    /// The nodes below an intermediate node; `None` for a page.
    pub(crate) kids: Option<Vec<SourceKid>>,
}

/// An entry of `/Kids`.
pub(crate) struct SourceKid {
    /// The object holding the node, or `None` when the array holds it directly, which PDF
    /// does not allow.
    pub(crate) object: Option<ObjectId>,
    /// The node.
    pub(crate) node: SourceNode,
}

impl FromPdfObject for SourceNode {
    fn from_pdf_object(
        mut context: ObjectContext<'_, impl ObjectAccess + ?Sized>,
    ) -> ReadResult<Self> {
        let dictionary = context.reborrow().decode()?;
        let mut entries = context.entries()?;
        let node_type: Option<PdfName> = entries.optional(b"Type")?;
        let is_page = match node_type.as_deref() {
            Some(b"Page") => true,
            Some(b"Pages") => false,
            _ => !entries.contains(b"Kids"),
        };
        if is_page {
            return Ok(Self {
                dictionary,
                kids: None,
            });
        }

        let array = entries.required::<PdfArray>(b"Kids")?;
        let mut elements = ArrayContext::new(&array, context.access());
        let mut kids = Vec::with_capacity(array.len());
        for (index, value) in array.iter().enumerate() {
            match elements.read(value) {
                Ok(node) => kids.push(SourceKid {
                    object: elements.reference_at(index),
                    node,
                }),
                Err(ObjectReadError::CyclicReference { .. }) => {}
                Err(error) => return Err(error),
            }
        }
        Ok(Self {
            dictionary,
            kids: Some(kids),
        })
    }
}
