//! The uses of content that is drawn in several places.
//!
//! An area covers content in one place. When the same content is drawn elsewhere as well, and
//! something else or nothing is removed from it there, the document keeps what the area covered.

use std::collections::HashMap;

use bytes::Bytes;
use pdf_object_reader::object_id::ObjectId;

/// One use of a content stream or an image.
#[derive(Debug)]
pub(crate) struct ContentUse {
    /// The object that holds it.
    pub(crate) object: ObjectId,
    /// The data of its streams that draw something. The same data can be in several objects.
    pub(crate) data: Vec<Bytes>,
    /// What this use became.
    pub(crate) output: Bytes,
    /// Whether an area covered some of it.
    pub(crate) is_covered: bool,
}

/// All uses that were redacted.
#[derive(Debug, Default)]
pub(crate) struct ContentUses {
    /// The uses.
    uses: Vec<ContentUse>,
}

impl ContentUses {
    /// Adds a use.
    pub(crate) fn add(&mut self, content: ContentUse) {
        self.uses.push(content);
    }

    /// The objects with content from which not every use lost what an area covered in one.
    pub(crate) fn divided(&self) -> Vec<ObjectId> {
        let mut by_data: HashMap<&Bytes, Vec<&ContentUse>> = HashMap::new();
        for content in &self.uses {
            for data in &content.data {
                by_data.entry(data).or_default().push(content);
            }
        }
        let shared = by_data.values().filter(|uses| {
            let mut outputs = uses.iter().map(|content| &content.output);
            let first = outputs.next();
            uses.iter().any(|content| content.is_covered)
                && outputs.any(|output| Some(output) != first)
        });
        let first = shared.filter_map(|uses| Some(uses.first()?.object));
        let mut objects: Vec<ObjectId> = first.collect();
        objects.sort_by_key(|object| object.number);
        objects.dedup();
        objects
    }
}
