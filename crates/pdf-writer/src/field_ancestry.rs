//! The groups above the form fields of an existing document.

use std::collections::BTreeSet;

use pdf_object_reader::{ObjectReader, dictionary::Dictionary, object_id::ObjectId};

use crate::edited_objects::EditedObjects;

/// A node above a field or widget: a group, or the field that a widget displays.
pub(crate) struct FieldGroup {
    /// The object holding it.
    pub(crate) object: ObjectId,
    /// Its entries.
    pub(crate) entries: Dictionary,
}

/// The nodes above a field or widget, from the nearest to the outermost.
///
/// It ends at a node that cannot be read, or that was reached before.
pub(crate) struct FieldAncestry<'reader, 'objects> {
    /// Reads the nodes.
    reader: &'reader ObjectReader<EditedObjects<'objects>>,
    /// The next node.
    next: Option<ObjectId>,
    /// The numbers of the objects reached.
    visited: BTreeSet<u32>,
}

impl<'reader, 'objects> FieldAncestry<'reader, 'objects> {
    /// The nodes above the one with the entries `node`, which `reader` reads.
    pub(crate) fn above(
        node: &Dictionary,
        reader: &'reader ObjectReader<EditedObjects<'objects>>,
    ) -> Self {
        Self {
            reader,
            next: node.reference(b"Parent"),
            visited: node.object_number().into_iter().collect(),
        }
    }
}

impl Iterator for FieldAncestry<'_, '_> {
    type Item = FieldGroup;

    fn next(&mut self) -> Option<Self::Item> {
        let object = self.next.take()?;
        if !self.visited.insert(object.number) {
            return None;
        }
        let entries: Dictionary = self.reader.read_indirect(object).ok()?;
        self.next = entries.reference(b"Parent");
        Some(FieldGroup { object, entries })
    }
}
