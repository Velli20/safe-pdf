//! The nodes above the form fields and widgets of a document.

use std::collections::BTreeSet;

use pdf_object_reader::{ObjectReader, ObjectSource, dictionary::Dictionary, object_id::ObjectId};

use crate::stored_field::StoredField;

/// The nodes above a field or widget, from the nearest to the outermost. Those are groups, and
/// for a widget the field it displays.
///
/// It ends at a node that cannot be read, or that was reached before.
pub(crate) struct FieldAncestry<'reader, S: ObjectSource> {
    /// Reads the nodes.
    reader: &'reader ObjectReader<S>,
    /// The next node.
    next: Option<ObjectId>,
    /// The numbers of the objects reached.
    visited: BTreeSet<u32>,
}

impl<'reader, S: ObjectSource> FieldAncestry<'reader, S> {
    /// The nodes above the one with the entries `node`, which `reader` reads.
    pub(crate) fn above(node: &Dictionary, reader: &'reader ObjectReader<S>) -> Self {
        Self {
            reader,
            next: node.reference(b"Parent"),
            visited: node.object_number().into_iter().collect(),
        }
    }
}

impl<S: ObjectSource> Iterator for FieldAncestry<'_, S> {
    type Item = StoredField;

    fn next(&mut self) -> Option<Self::Item> {
        let object = self.next.take()?;
        if !self.visited.insert(object.number) {
            return None;
        }
        let node = StoredField::read(object, self.reader).ok()?;
        self.next = node.entries.reference(b"Parent");
        Some(node)
    }
}
