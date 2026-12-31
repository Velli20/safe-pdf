//! Names for the resources a content stream uses.

use std::collections::BTreeMap;

use pdf_color_space::{icc_profile::IccProfile, spot_color::SpotColor};
use pdf_font_embedding::{EmbeddedFont, GlyphlessFont, StandardFont};
use pdf_image::ImageXObject;
use pdf_object_reader::{
    FromPdfObject, ObjectAccess, ObjectContext, ReadResult, dictionary::Dictionary,
    object_variant::ObjectVariant, pdf_name::PdfName,
};
use pdf_object_writer::{ObjectRef, ObjectStore, ObjectWriteResult, ToPdfObject};
use pdf_optional_content::Layer;
use pdf_resources::form::FormXObject;

use crate::error::WriteResult;

/// The names of the color spaces that stand for those of devices.
const DEFAULT_COLOR_SPACES: [&[u8]; 3] = [b"DefaultGray", b"DefaultRGB", b"DefaultCMYK"];

/// A subdictionary of a resource dictionary.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum ResourceCategory {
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
    /// Every category.
    const ALL: [Self; 7] = [
        Self::ColorSpace,
        Self::GraphicsState,
        Self::Font,
        Self::Pattern,
        Self::Properties,
        Self::Shading,
        Self::XObject,
    ];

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
pub(crate) trait Resource {
    /// The subdictionary that names objects of this type.
    const CATEGORY: ResourceCategory;
}

impl Resource for IccProfile {
    const CATEGORY: ResourceCategory = ResourceCategory::ColorSpace;
}

impl Resource for SpotColor {
    const CATEGORY: ResourceCategory = ResourceCategory::ColorSpace;
}

impl Resource for ImageXObject {
    const CATEGORY: ResourceCategory = ResourceCategory::XObject;
}

impl Resource for FormXObject {
    const CATEGORY: ResourceCategory = ResourceCategory::XObject;
}

impl Resource for EmbeddedFont {
    const CATEGORY: ResourceCategory = ResourceCategory::Font;
}

impl Resource for StandardFont {
    const CATEGORY: ResourceCategory = ResourceCategory::Font;
}

impl Resource for GlyphlessFont {
    const CATEGORY: ResourceCategory = ResourceCategory::Font;
}

impl Resource for Layer {
    const CATEGORY: ResourceCategory = ResourceCategory::Properties;
}

/// The resource dictionary of one content stream, new or read from an existing page.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct ResourceBuilder {
    /// The named resources of each category.
    categories: BTreeMap<ResourceCategory, Dictionary>,
    /// Entries of an existing dictionary that name no resources, such as `/ProcSet`.
    other: Dictionary,
}

impl ResourceBuilder {
    /// The name of `resource`, assigned on first use. Names already taken are kept.
    pub(crate) fn name<T: Resource>(&mut self, resource: ObjectRef<T>) -> PdfName {
        self.add(T::CATEGORY, ObjectVariant::Reference(resource.id()))
    }

    /// The name of `resource`, which is of `category`, assigned on first use.
    pub(crate) fn add(&mut self, category: ResourceCategory, resource: ObjectVariant) -> PdfName {
        let named = self.categories.entry(category).or_default();
        if let Some((known, _)) = named.iter().find(|(_, known)| **known == resource) {
            return PdfName::from_bytes(known);
        }
        let mut number = named.len();
        let name = loop {
            let name = format!("{}{number}", category.name_prefix());
            if named.get(name.as_bytes()).is_none() {
                break PdfName::from_bytes(name);
            }
            number = number.saturating_add(1);
        };
        named.insert(name.clone(), resource);
        name
    }

    /// Takes over the resource of `category` that `source` calls `name`, and changes `name` if it
    /// stands for another one here. Returns whether `source` has it.
    pub(crate) fn adopt(
        &mut self,
        category: ResourceCategory,
        name: &mut PdfName,
        source: &Self,
    ) -> bool {
        let Some(resource) = source.get(category, name) else {
            return false;
        };
        match self.get(category, name) {
            Some(known) if known == resource => {}
            Some(_) => *name = self.add(category, resource.clone()),
            None => self.insert(category, name.clone(), resource.clone()),
        }
        true
    }

    /// The resource dictionary.
    pub(crate) fn dictionary(&self) -> ObjectVariant {
        let mut dictionary = self.other.clone();
        for (category, named) in &self.categories {
            dictionary.insert(category.key(), ObjectVariant::Dictionary(named.clone()));
        }
        ObjectVariant::Dictionary(dictionary)
    }

    /// The resource of `category` called `name`.
    pub(crate) fn get(&self, category: ResourceCategory, name: &PdfName) -> Option<&ObjectVariant> {
        self.categories.get(&category)?.get(name.as_bytes())
    }

    /// The resources of `category`.
    pub(crate) fn of_category(
        &self,
        category: ResourceCategory,
    ) -> impl Iterator<Item = &ObjectVariant> {
        let named = self.categories.get(&category).into_iter();
        named.flat_map(|named| named.iter().map(|(_, resource)| resource))
    }

    /// Makes `resource` the one of `category` called `name`.
    pub(crate) fn insert(
        &mut self,
        category: ResourceCategory,
        name: PdfName,
        resource: ObjectVariant,
    ) {
        let named = self.categories.entry(category).or_default();
        named.insert(name, resource);
    }

    /// Only the color spaces that stand for those of devices.
    pub(crate) fn default_color_spaces(&self) -> Self {
        let mut defaults = Self::default();
        for name in DEFAULT_COLOR_SPACES.map(PdfName::from_bytes) {
            if let Some(space) = self.get(ResourceCategory::ColorSpace, &name) {
                defaults.insert(ResourceCategory::ColorSpace, name, space.clone());
            }
        }
        defaults
    }

    /// These resources with each one replaced by what `map` returns for it.
    ///
    /// # Errors
    /// Fails when `map` does.
    pub(crate) fn try_map(
        &self,
        mut map: impl FnMut(&ObjectVariant) -> WriteResult<ObjectVariant>,
    ) -> WriteResult<Self> {
        let mut mapped = Self::default();
        for (category, named) in &self.categories {
            for (name, resource) in named.iter() {
                mapped.insert(*category, PdfName::from_bytes(name), map(resource)?);
            }
        }
        Ok(mapped)
    }

    /// Adds the resources of `ancestor`, a node above the page in the page tree, under the
    /// names that are not taken.
    pub(crate) fn inherit(&mut self, ancestor: Self) {
        for (category, inherited) in ancestor.categories {
            let named = self.categories.entry(category).or_default();
            for (name, resource) in inherited {
                if named.get(&name).is_none() {
                    named.insert(name, resource);
                }
            }
        }
        for (key, value) in ancestor.other {
            if self.other.get(&key).is_none() {
                self.other.insert(key, value);
            }
        }
    }
}

/// Reads a resource dictionary without decoding the resources. A category that is not a
/// dictionary names none.
impl FromPdfObject for ResourceBuilder {
    fn from_pdf_object(
        mut context: ObjectContext<'_, impl ObjectAccess + ?Sized>,
    ) -> ReadResult<Self> {
        let mut other: Dictionary = context.reborrow().decode()?;
        let mut entries = context.entries()?;
        let mut categories = BTreeMap::new();
        for category in ResourceCategory::ALL {
            other.take(category.key());
            if let Some(named) = entries.lenient(category.key()) {
                categories.insert(category, named);
            }
        }
        Ok(Self { categories, other })
    }
}

impl ToPdfObject for ResourceBuilder {
    fn to_pdf_object(&self, _objects: &mut ObjectStore) -> ObjectWriteResult<ObjectVariant> {
        Ok(self.dictionary())
    }
}
