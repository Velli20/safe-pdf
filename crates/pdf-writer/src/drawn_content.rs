//! Finished drawings.

use bytes::Bytes;
use pdf_object_reader::object_variant::ObjectVariant;
use pdf_object_writer::{DictionaryEncoder, ObjectWriteResult};

use crate::resource_builder::ResourceBuilder;

/// What a page, form XObject or tiling pattern draws, with the resources it names.
#[derive(Debug)]
pub(crate) struct DrawnContent {
    /// The operators, as content-stream bytes.
    pub(crate) operators: Bytes,
    /// What the operators use.
    pub(crate) resources: ResourceBuilder,
}

impl DrawnContent {
    /// The content as a stream with its resources, described further by `dictionary`.
    pub(crate) fn to_stream(
        &self,
        mut dictionary: DictionaryEncoder<'_>,
    ) -> ObjectWriteResult<ObjectVariant> {
        dictionary.entry(b"Resources", &self.resources)?;
        Ok(dictionary.finish_stream(self.operators.clone()))
    }
}
