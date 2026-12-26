//! Places in the document that links and bookmarks lead to.
//!
//! Destinations use the model annotations are read into, so a destination taken from one
//! document can be written to another.

use pdf_annotation_core::pdf_data::{
    AnnotationDestination, DestinationTarget, ExplicitDestination,
};
use pdf_object_reader::{object_id::ObjectId, object_variant::ObjectVariant};

use crate::{
    error::{WriteError, WriteResult},
    object_ref::ObjectRef,
    object_store::ObjectStore,
    page::Page,
    to_pdf_object::{ByteString, ToPdfObject},
};

/// A destination that links refer to by name, so they need not know its page yet.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct NamedDestination(pub ExplicitDestination);

impl From<ObjectRef<Page>> for DestinationTarget {
    fn from(page: ObjectRef<Page>) -> Self {
        let id = page.id();
        Self::Reference {
            number: id.number,
            generation: id.generation,
        }
    }
}

impl ToPdfObject for DestinationTarget {
    fn to_pdf_object(&self, _objects: &mut ObjectStore) -> WriteResult<ObjectVariant> {
        match self {
            Self::Null => Ok(ObjectVariant::Null),
            Self::Dictionary => Err(WriteError::IncompleteAction(
                "a destination on an unidentified page",
            )),
            Self::Reference { number, generation } => Ok(ObjectVariant::Reference(ObjectId::new(
                *number,
                *generation,
            ))),
            Self::PageIndex { index } => Ok(ObjectVariant::Integer(i64::from(*index))),
        }
    }
}

/// The elements of a destination array.
struct DestinationArray<'a> {
    /// The page.
    page: &'a DestinationTarget,
    /// How the page is fit into the window.
    mode: &'static [u8],
    /// The part of the page shown. An absent value leaves the viewer's current one.
    view: Vec<Option<f64>>,
}

impl<'a> From<&'a ExplicitDestination> for DestinationArray<'a> {
    fn from(destination: &'a ExplicitDestination) -> Self {
        let array = |page, mode, view| Self { page, mode, view };
        match destination {
            ExplicitDestination::Xyz {
                page,
                left,
                top,
                zoom,
            } => array(page, b"XYZ", vec![*left, *top, *zoom]),
            ExplicitDestination::Fit { page } => array(page, b"Fit", Vec::new()),
            ExplicitDestination::FitH { page, top } => array(page, b"FitH", vec![*top]),
            ExplicitDestination::FitV { page, left } => array(page, b"FitV", vec![*left]),
            ExplicitDestination::FitR {
                page,
                left,
                bottom,
                right,
                top,
            } => {
                let view = [*left, *bottom, *right, *top].map(Some);
                array(page, b"FitR", view.to_vec())
            }
            ExplicitDestination::FitB { page } => array(page, b"FitB", Vec::new()),
            ExplicitDestination::FitBH { page, top } => array(page, b"FitBH", vec![*top]),
            ExplicitDestination::FitBV { page, left } => array(page, b"FitBV", vec![*left]),
        }
    }
}

impl ToPdfObject for ExplicitDestination {
    fn to_pdf_object(&self, objects: &mut ObjectStore) -> WriteResult<ObjectVariant> {
        let DestinationArray { page, mode, view } = self.into();
        let mut array = vec![
            page.to_pdf_object(objects)?,
            ObjectVariant::name_from_bytes(mode),
        ];
        for value in view {
            array.push(value.to_pdf_object(objects)?);
        }
        Ok(ObjectVariant::Array(array.into()))
    }
}

impl ToPdfObject for AnnotationDestination {
    fn to_pdf_object(&self, objects: &mut ObjectStore) -> WriteResult<ObjectVariant> {
        match self {
            Self::Named { name } => ByteString(name).to_pdf_object(objects),
            Self::Explicit(destination) => destination.to_pdf_object(objects),
        }
    }
}

impl ToPdfObject for NamedDestination {
    fn to_pdf_object(&self, objects: &mut ObjectStore) -> WriteResult<ObjectVariant> {
        self.0.to_pdf_object(objects)
    }
}
