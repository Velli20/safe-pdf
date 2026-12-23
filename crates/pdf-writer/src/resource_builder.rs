//! Names for the resources a content stream uses.

use std::collections::BTreeMap;

use pdf_object_reader::{object_id::ObjectId, object_variant::ObjectVariant, pdf_name::PdfName};

use crate::{
    encode::ToPdfObject, error::WriteResult, object_ref::ObjectRef, object_store::ObjectStore,
};

/// A subdictionary of a resource dictionary.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum ResourceCategory {
    /// `/ColorSpace`
    ColorSpace,
    /// `/ExtGState`
    GraphicsState,
    /// `/Font`
    Font,
    /// `/Pattern`
    Pattern,
    /// `/Properties`
    Properties,
    /// `/Shading`
    Shading,
    /// `/XObject`
    XObject,
}

/// An object content streams use by name.
pub trait Resource {
    /// The subdictionary that names objects of this type.
    const CATEGORY: ResourceCategory;
}

/// A resource with the name it was given.
#[derive(Debug, Clone)]
struct NamedResource {
    /// The name operators use.
    name: PdfName,
    /// The object it stands for.
    object: ObjectId,
}

/// The resource dictionary of one content stream.
#[derive(Debug, Default)]
pub struct ResourceBuilder {
    /// The named resources of each category.
    resources: BTreeMap<ResourceCategory, Vec<NamedResource>>,
}

impl ResourceBuilder {
    /// The name of `resource`, assigned on first use.
    pub fn name<T: Resource>(&mut self, resource: ObjectRef<T>) -> PdfName {
        todo!("reuse the object's name in T::CATEGORY or assign a new one")
    }
}

impl ToPdfObject for ResourceBuilder {
    fn to_pdf_object(&self, objects: &mut ObjectStore) -> WriteResult<ObjectVariant> {
        todo!("write one subdictionary per category")
    }
}
