//! Cross-reference tables and streams.

use std::collections::BTreeMap;

use pdf_object_reader::{
    cross_reference_table::CrossReferenceEntryType, dictionary::Dictionary, object_id::ObjectId,
};

use crate::{error::WriteResult, save_options::FileLayout};

/// Collects where each object was written and writes the section that locates them.
#[derive(Debug, Default)]
pub struct CrossReferenceWriter {
    /// The entries of this section by object number.
    entries: BTreeMap<u32, CrossReferenceEntryType>,
}

impl CrossReferenceWriter {
    /// Records an object written at `byte_offset`.
    pub fn record(&mut self, id: ObjectId, byte_offset: usize) {
        self.entries.insert(
            id.number,
            CrossReferenceEntryType::new_normal(byte_offset, id.generation),
        );
    }

    /// Records an object packed into the object stream `stream`.
    pub fn record_compressed(&mut self, id: ObjectId, stream: ObjectId) {
        self.entries.insert(
            id.number,
            CrossReferenceEntryType::new_compressed(stream.number),
        );
    }

    /// The section, `trailer`'s entries and `startxref`, to be written at `byte_offset` in the
    /// file.
    ///
    /// A cross-reference stream is never encrypted. An incremental update must use the
    /// layout of the section it follows.
    ///
    /// # Errors
    /// Fails when `trailer` cannot be written.
    pub fn finish(
        self,
        layout: FileLayout,
        trailer: Dictionary,
        byte_offset: usize,
    ) -> WriteResult<Vec<u8>> {
        todo!("write a table and trailer, or a cross-reference stream, then startxref")
    }
}
