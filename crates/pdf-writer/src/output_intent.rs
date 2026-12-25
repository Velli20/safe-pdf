//! The output conditions a document's colors are meant for.

use pdf_object_reader::object_variant::ObjectVariant;

use crate::{
    color::IccProfile, error::WriteResult, object_ref::ObjectRef, object_store::ObjectStore,
    to_pdf_object::ToPdfObject,
};

/// An output condition. PDF/A needs one to give device colors a meaning.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutputIntent {
    /// The profile of the output device.
    pub profile: ObjectRef<IccProfile>,
    /// The condition's identifier, such as `sRGB IEC61966-2.1`.
    pub condition: String,
}

impl ToPdfObject for OutputIntent {
    #[expect(unused_variables, reason = "not implemented yet")]
    fn to_pdf_object(&self, objects: &mut ObjectStore) -> WriteResult<ObjectVariant> {
        todo!("write a /GTS_PDFA1 output intent")
    }
}
