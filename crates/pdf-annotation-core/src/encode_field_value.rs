//! Encoding of field values.

use pdf_object_reader::object_variant::ObjectVariant;
use pdf_object_writer::{ByteString, ObjectStore, ObjectWriteResult, ToPdfObject};

use crate::{encode_error::AnnotationEncodeError, pdf_data::WidgetFieldValue};

impl ToPdfObject for WidgetFieldValue {
    fn to_pdf_object(&self, objects: &mut ObjectStore) -> ObjectWriteResult<ObjectVariant> {
        match self {
            Self::Bytes(bytes) => ByteString(bytes).to_pdf_object(objects),
            Self::Array(values) => values.as_slice().to_pdf_object(objects),
            Self::Null => Ok(ObjectVariant::Null),
            Self::Dictionary => Err(AnnotationEncodeError::IncompleteFieldValue.into()),
        }
    }
}
