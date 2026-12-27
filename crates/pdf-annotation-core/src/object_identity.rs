//! References to objects of a document, as annotations and destinations state them.

use pdf_object_reader::object_id::ObjectId;

use crate::{models::AnnotationId, pdf_data::DestinationTarget};

/// The annotation written as an object, such as the one a popup belongs to.
impl From<ObjectId> for AnnotationId {
    fn from(annotation: ObjectId) -> Self {
        Self(annotation.number)
    }
}

/// The page that is an object.
impl From<ObjectId> for DestinationTarget {
    fn from(page: ObjectId) -> Self {
        Self::Reference {
            number: page.number,
            generation: page.generation,
        }
    }
}
