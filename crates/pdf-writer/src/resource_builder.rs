//! Names for the resources a content stream uses.

use std::{
    collections::{BTreeMap, BTreeSet},
    mem,
};

use pdf_color_space::{icc_profile::IccProfile, spot_color::SpotColor};
use pdf_content_stream_operators::{
    marked_content_operators::MarkedContentProperties, variants::PdfOperatorVariant,
};
use pdf_font_embedding::{EmbeddedFont, GlyphlessFont, StandardFont};
use pdf_image::ImageXObject;
use pdf_object_reader::{
    FromPdfObject, ObjectAccess, ObjectContext, ReadResult, dictionary::Dictionary,
    object_id::ObjectId, object_variant::ObjectVariant, pdf_name::PdfName,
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

/// The names of resources that a content stream uses.
#[derive(Debug, Default)]
pub(crate) struct UsedResources {
    /// The names of each category.
    names: BTreeMap<ResourceCategory, BTreeSet<PdfName>>,
}

impl UsedResources {
    /// Finds what `operators` name.
    pub(crate) fn of(operators: &[PdfOperatorVariant]) -> Self {
        let mut used = Self::default();
        used.extend(operators);
        used
    }

    /// Adds what `operators` name.
    pub(crate) fn extend(&mut self, operators: &[PdfOperatorVariant]) {
        for operator in operators {
            match operator {
                PdfOperatorVariant::InvokeXObject { name } => {
                    self.add(ResourceCategory::XObject, name);
                }
                PdfOperatorVariant::SetGraphicsStateFromDict { dict_name } => {
                    self.add(ResourceCategory::GraphicsState, dict_name);
                }
                PdfOperatorVariant::PaintShading { name } => {
                    self.add(ResourceCategory::Shading, name);
                }
                PdfOperatorVariant::SetStrokingColor(color)
                | PdfOperatorVariant::SetNonStrokingColor(color) => {
                    if let Some(name) = &color.pattern {
                        self.add(ResourceCategory::Pattern, name);
                    }
                }
                PdfOperatorVariant::BeginMarkedContentWithProps(begin) => {
                    if let Some(MarkedContentProperties::Named(name)) = begin.property_list() {
                        self.add(ResourceCategory::Properties, name);
                    }
                }
                PdfOperatorVariant::SetFont { name, .. } => {
                    self.add(ResourceCategory::Font, name);
                }
                _ => {}
            }
        }
    }

    /// The category and name of each.
    pub(crate) fn iter(&self) -> impl Iterator<Item = (ResourceCategory, &PdfName)> {
        let names = self.names.iter();
        names.flat_map(|(category, names)| names.iter().map(|name| (*category, name)))
    }

    /// Whether `name` of `category` is used.
    fn contains(&self, category: ResourceCategory, name: &[u8]) -> bool {
        let names = self.names.get(&category);
        names.is_some_and(|names| names.contains(&PdfName::from_bytes(name)))
    }

    /// Adds `name` of `category`.
    fn add(&mut self, category: ResourceCategory, name: &PdfName) {
        self.names.entry(category).or_default().insert(name.clone());
    }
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

    /// Leaves out what content that uses only `used` does not need, except for color spaces and
    /// fonts, which can apply without being named.
    pub(crate) fn retain(&mut self, used: &UsedResources) {
        for (category, named) in &mut self.categories {
            if matches!(
                category,
                ResourceCategory::ColorSpace | ResourceCategory::Font
            ) {
                continue;
            }
            *named = mem::take(named)
                .into_iter()
                .filter(|(name, _)| used.contains(*category, name.as_ref()))
                .collect();
        }
        self.categories.retain(|_, named| !named.is_empty());
    }

    /// Leaves out what only content that was removed needed: that used `released`, and what is left
    /// uses `kept`.
    pub(crate) fn release(&mut self, released: &UsedResources, kept: &UsedResources) {
        for (category, named) in &mut self.categories {
            *named = mem::take(named)
                .into_iter()
                .filter(|(name, _)| {
                    let name = name.as_ref();
                    !released.contains(*category, name) || kept.contains(*category, name)
                })
                .collect();
        }
        self.categories.retain(|_, named| !named.is_empty());
    }

    /// Leaves out the resources that are objects for which `is_used` returns `false`, and returns
    /// how many there were. Color spaces are kept, since they can apply without being named.
    pub(crate) fn retain_objects(&mut self, is_used: impl Fn(ObjectId) -> bool) -> usize {
        let count =
            |builder: &Self| -> usize { builder.categories.values().map(Dictionary::len).sum() };
        let before = count(self);
        for (category, named) in &mut self.categories {
            if *category == ResourceCategory::ColorSpace {
                continue;
            }
            *named = mem::take(named)
                .into_iter()
                .filter(|(_, resource)| match resource {
                    ObjectVariant::Reference(id) => is_used(*id),
                    _ => true,
                })
                .collect();
        }
        self.categories.retain(|_, named| !named.is_empty());
        before.saturating_sub(count(self))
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
