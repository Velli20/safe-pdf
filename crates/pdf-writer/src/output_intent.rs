//! The output conditions a document's colors are meant for.

use pdf_object_reader::object_variant::ObjectVariant;

use crate::{
    dictionary_encoder::DictionaryEncoder,
    error::{WriteError, WriteResult},
    icc_profile::{IccHeader, IccProfile},
    object_ref::ObjectRef,
    object_store::ObjectStore,
    object_write_error::ObjectWriteResult,
    to_pdf_object::{TextString, ToPdfObject},
};

/// An output condition. PDF/A needs one to give device colors a meaning.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutputIntent {
    /// The profile of the output device: a printer or monitor profile for gray, RGB or CMYK.
    pub profile: ObjectRef<IccProfile>,
    /// The condition's identifier, such as `sRGB IEC61966-2.1`.
    pub condition: String,
}

impl OutputIntent {
    /// The stream with the profile. The profile's own object is the color space using it.
    ///
    /// # Errors
    /// Fails when the profile is not one of this document, or not that of an output device.
    fn profile_stream(&self, objects: &ObjectStore) -> WriteResult<ObjectVariant> {
        let Some(ObjectVariant::Array(space)) = objects.get(self.profile.id().number) else {
            return Err(WriteError::MalformedProfile);
        };
        let Some(ObjectVariant::Reference(profile)) = space.get(1) else {
            return Err(WriteError::MalformedProfile);
        };
        IccHeader::read_object(objects, *profile)
            .filter(|header| header.is_output())
            .map(|_| ObjectVariant::Reference(*profile))
            .ok_or(WriteError::MalformedProfile)
    }
}

impl ToPdfObject for OutputIntent {
    fn to_pdf_object(&self, objects: &mut ObjectStore) -> ObjectWriteResult<ObjectVariant> {
        let profile = self.profile_stream(objects)?;
        let condition = TextString(&self.condition);
        let mut dictionary = DictionaryEncoder::new(objects);
        dictionary.name(b"Type", b"OutputIntent");
        dictionary.name(b"S", b"GTS_PDFA1");
        dictionary.entry(b"OutputConditionIdentifier", &condition)?;
        // Describes conditions that are not in a public registry.
        dictionary.entry(b"Info", &condition)?;
        dictionary.object(b"DestOutputProfile", profile);
        Ok(dictionary.finish())
    }
}
