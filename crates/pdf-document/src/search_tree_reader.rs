//! Reading of the trees that hold values by name or number.

use std::collections::BTreeSet;

use pdf_object_reader::{
    FromPdfObject, ObjectAccess, ObjectContext, ObjectReader, ObjectSource, ReadResult,
    object_id::ObjectId, object_variant::ObjectVariant, pdf_array::PdfArray,
};

/// A value of an existing tree with its key.
pub struct ReadPair {
    /// The key.
    pub key: ObjectVariant,
    /// The value.
    pub value: ObjectVariant,
}

/// A node of an existing tree. What is damaged reads as empty.
struct ReadNode {
    /// The nodes below.
    kids: PdfArray,
    /// The values of a number tree.
    numbers: PdfArray,
    /// The values of a name tree.
    names: PdfArray,
}

impl FromPdfObject for ReadNode {
    fn from_pdf_object(context: ObjectContext<'_, impl ObjectAccess + ?Sized>) -> ReadResult<Self> {
        let mut dictionary = context.dictionary()?;
        Ok(Self {
            kids: dictionary.lenient(b"Kids").unwrap_or_default(),
            numbers: dictionary.lenient(b"Nums").unwrap_or_default(),
            names: dictionary.lenient(b"Names").unwrap_or_default(),
        })
    }
}

/// Reads every value of an existing tree.
pub struct SearchTreeReader<'a, S> {
    /// The document.
    reader: &'a ObjectReader<S>,
    /// The nodes read so far, since a damaged tree can contain itself.
    visited: BTreeSet<ObjectId>,
}

impl<'a, S: ObjectSource> SearchTreeReader<'a, S> {
    /// Creates a reader of a tree in the document of `reader`.
    pub fn new(reader: &'a ObjectReader<S>) -> Self {
        Self {
            reader,
            visited: BTreeSet::new(),
        }
    }

    /// Reads the values at or below the node `root`, in no particular order. Damaged nodes
    /// are skipped.
    pub fn read(mut self, root: Option<&ObjectVariant>) -> Vec<ReadPair> {
        let mut pairs = Vec::new();
        let mut pending: Vec<ObjectVariant> = root.cloned().into_iter().collect();
        while let Some(node) = pending.pop() {
            if let ObjectVariant::Reference(id) = node
                && !self.visited.insert(id)
            {
                continue;
            }
            let Ok(node) = self.reader.read::<ReadNode>(&node) else {
                continue;
            };
            pending.extend(node.kids);
            for listed in [node.numbers, node.names] {
                let (listed, _) = listed.as_slice().as_chunks::<2>();
                pairs.extend(listed.iter().map(|[key, value]| ReadPair {
                    key: key.clone(),
                    value: value.clone(),
                }));
            }
        }
        pairs
    }
}
