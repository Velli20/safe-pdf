//! Names for the resources a content stream uses.

use std::collections::BTreeMap;

use pdf_object_reader::{object_id::ObjectId, object_variant::ObjectVariant, pdf_name::PdfName};

use crate::{
    dictionary_encoder::DictionaryEncoder, encode::ToPdfObject, error::WriteResult,
    object_ref::ObjectRef, object_store::ObjectStore,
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

impl ResourceCategory {
    /// The key of the subdictionary.
    fn key(self) -> &'static [u8] {
        match self {
            Self::ColorSpace => b"ColorSpace",
            Self::GraphicsState => b"ExtGState",
            Self::Font => b"Font",
            Self::Pattern => b"Pattern",
            Self::Properties => b"Properties",
            Self::Shading => b"Shading",
            Self::XObject => b"XObject",
        }
    }

    /// What names in the subdictionary start with, before their number.
    fn name_prefix(self) -> &'static str {
        match self {
            Self::ColorSpace => "CS",
            Self::GraphicsState => "GS",
            Self::Font => "F",
            Self::Pattern => "P",
            Self::Properties => "MC",
            Self::Shading => "Sh",
            Self::XObject => "X",
        }
    }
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
        let object = resource.id();
        let named = self.resources.entry(T::CATEGORY).or_default();
        if let Some(known) = named.iter().find(|known| known.object == object) {
            return known.name.clone();
        }
        let name = format!("{}{}", T::CATEGORY.name_prefix(), named.len());
        let name = PdfName::from(name.into_bytes());
        named.push(NamedResource {
            name: name.clone(),
            object,
        });
        name
    }
}

impl ToPdfObject for ResourceBuilder {
    fn to_pdf_object(&self, objects: &mut ObjectStore) -> WriteResult<ObjectVariant> {
        let mut dictionary = DictionaryEncoder::new(objects);
        for (category, named) in &self.resources {
            let subdictionary = named
                .iter()
                .map(|resource| {
                    let reference = ObjectVariant::Reference(resource.object);
                    (resource.name.clone(), reference)
                })
                .collect();
            dictionary.object(category.key(), ObjectVariant::Dictionary(subdictionary));
        }
        Ok(dictionary.finish())
    }
}
