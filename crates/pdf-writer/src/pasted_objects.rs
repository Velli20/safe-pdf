//! Copied objects with everything they use in the document they are pasted into.

use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

use pdf_color_space::color_space::ColorSpace;
use pdf_content_stream_operators::{
    color_operators::ColorOperands,
    marked_content_operators::{BeginMarkedContentWithProps, MarkedContentProperties},
    variants::PdfOperatorVariant as Operator,
};
use pdf_graphics::rect::Rect;
use pdf_object_reader::{
    ObjectReader, dictionary::Dictionary, object_id::ObjectId, object_variant::ObjectVariant,
    pdf_name::PdfName,
};

use crate::{
    copied_layers::CopiedLayers,
    copied_objects::CopiedObjects,
    edited_document::EditedDocument,
    edited_form::EditedForm,
    edited_objects::EditedObjects,
    error::WriteResult,
    object_copier::{CopyScope, ObjectCopier},
    resource_builder::{ResourceBuilder, ResourceCategory},
    resource_usage::ResourceUsage,
};

/// Copied objects as the document they are pasted into can draw them.
pub(crate) struct PastedObjects<'a> {
    /// Draws them, with the names in `resources`.
    pub(crate) operators: &'a [Operator],
    /// What they use, in that document.
    pub(crate) resources: ResourceBuilder,
    /// Whether something they draw finds its resources in those of the content around it, so that
    /// the names have to stay.
    pub(crate) lends_resources: bool,
    /// Whether one of them is a form XObject.
    pub(crate) has_form: bool,
    /// Encloses the visible part of them.
    pub(crate) bounds: Rect,
}

impl<'a> PastedObjects<'a> {
    /// Adds what `copied` uses to `document`, unless that has it already. It never shares the
    /// forms `open`, in which the objects could be pasted.
    ///
    /// # Errors
    /// Fails halfway when something cannot be read or no object numbers are left.
    pub(crate) fn add(
        copied: &'a CopiedObjects,
        document: &mut EditedDocument,
        open: &[ObjectId],
    ) -> WriteResult<Self> {
        let CopiedObjects {
            operators,
            resources,
            source,
            pages,
            bounds,
        } = copied;
        let pending = source.pending_fonts()?;
        let objects = source.objects().with_pending(&pending);
        let used = resources.used_by(operators);
        let reader = objects.reader();
        let lends_resources = used.values().any(|used| used.borrows_resources(&reader));
        let has_form = used.values().any(|used| used.is_form(&reader));
        let needed = if lends_resources {
            resources.clone()
        } else {
            resources.only(&used)
        };

        let places = source.destinations(pages.as_slice())?;
        let mut copier = ObjectCopier::new(objects, CopyScope::Import(&places));
        if Arc::ptr_eq(&source.source, &document.source) {
            copier.keep(shared_objects(source, document, &needed, open));
        }
        // They lead to everything else in the document.
        for page in pages {
            copier.leave_out(*page);
        }
        for node in EditedForm::read(source)?.nodes(source) {
            copier.leave_out(node);
        }
        let store = &mut document.assets.objects;
        let resources = needed.try_map(|resource| copier.copy_value(resource, store))?;
        copier.copy_pending(store)?;
        CopiedLayers::find(source, &copier)?.write(document)?;
        Ok(Self {
            operators,
            resources,
            lends_resources,
            has_form,
            bounds: *bounds,
        })
    }

    /// The operators with the names that their resources get in `resources`, to which they are
    /// added. Operators whose resource is missing have no effect and are left out.
    pub(crate) fn renamed_for(&self, resources: &mut ResourceBuilder) -> Vec<Operator> {
        let mut names = ResourceNames {
            from: &self.resources,
            to: resources,
        };
        let operators = self.operators.iter();
        operators
            .filter_map(|operator| names.rename(operator))
            .collect()
    }
}

/// The numbers of the objects that `resources` of `earlier` lead to and that are the same in
/// `current`, a later or earlier state of that document, with all they lead to. After changes are
/// undone, a number can stand for something else.
fn shared_objects(
    earlier: &EditedDocument,
    current: &EditedDocument,
    resources: &ResourceBuilder,
    excluded: &[ObjectId],
) -> BTreeSet<u32> {
    let mut usage = ResourceUsage::new(earlier.objects());
    usage.add_page(0, &resources.dictionary());
    let is_same = |number: u32| {
        !excluded.iter().any(|id| id.number == number)
            && current
                .assets
                .fonts
                .provides(&earlier.assets.fonts, number)
                .unwrap_or_else(|| earlier.objects().get(number) == current.objects().get(number))
    };
    let found: BTreeSet<u32> = usage.objects().collect();
    let differing = found.iter().copied().filter(|number| !is_same(*number));
    let outdated = usage.users_of(differing);
    found.difference(&outdated).copied().collect()
}

/// A resource that operators name.
pub(crate) struct UsedResource {
    /// What it is.
    category: ResourceCategory,
    /// Its value or a reference to it.
    value: ObjectVariant,
}

/// The entries that tell what an object is.
struct ResourceKind {
    /// Its `/Subtype`.
    subtype: Option<PdfName>,
    /// Whether it has `/Resources`.
    has_resources: bool,
}

impl UsedResource {
    /// Reads what kind of object it is.
    fn kind(&self, reader: &ObjectReader<EditedObjects<'_>>) -> Option<ResourceKind> {
        let object = match &self.value {
            ObjectVariant::Reference(id) => reader.source().get(id.number)?,
            value => value,
        };
        let entries: &Dictionary = match object {
            ObjectVariant::Dictionary(entries) => entries,
            ObjectVariant::Stream(stream) => &stream.dictionary,
            _ => return None,
        };
        Some(ResourceKind {
            subtype: reader.lenient(entries, b"Subtype"),
            has_resources: reader
                .lenient::<Dictionary>(entries, b"Resources")
                .is_some(),
        })
    }

    /// Whether it is a form XObject.
    fn is_form(&self, reader: &ObjectReader<EditedObjects<'_>>) -> bool {
        self.category == ResourceCategory::XObject
            && self.kind(reader).is_some_and(|kind| kind.is(b"Form"))
    }

    /// Whether it draws with the resources of the content that uses it.
    fn borrows_resources(&self, reader: &ObjectReader<EditedObjects<'_>>) -> bool {
        let subtype: &[u8] = match self.category {
            ResourceCategory::XObject => b"Form",
            ResourceCategory::Font => b"Type3",
            _ => return false,
        };
        self.kind(reader)
            .is_some_and(|kind| kind.is(subtype) && !kind.has_resources)
    }
}

impl ResourceKind {
    /// Whether it has this `subtype`.
    fn is(&self, subtype: &[u8]) -> bool {
        self.subtype
            .as_ref()
            .is_some_and(|own| own.as_bytes() == subtype)
    }
}

/// A resource by its category and name.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct ResourceKey {
    /// What it is.
    pub(crate) category: ResourceCategory,
    /// Its name.
    pub(crate) name: PdfName,
}

impl ResourceKey {
    /// The resource that `operator` names, if it names one.
    fn of(operator: &Operator) -> Option<Self> {
        let key = |category, name: &PdfName| {
            Some(Self {
                category,
                name: name.clone(),
            })
        };
        match operator {
            Operator::SetFont { name, .. } => key(ResourceCategory::Font, name),
            Operator::InvokeXObject { name } => key(ResourceCategory::XObject, name),
            Operator::PaintShading { name } => key(ResourceCategory::Shading, name),
            Operator::SetGraphicsStateFromDict { dict_name } => {
                key(ResourceCategory::GraphicsState, dict_name)
            }
            Operator::SetStrokeColorSpace { name }
            | Operator::SetNonStrokingColorSpace { name } => {
                if ColorSpace::from_reserved_name(name.as_bytes()).is_some() {
                    return None;
                }
                key(ResourceCategory::ColorSpace, name)
            }
            Operator::SetStrokingColor(color) | Operator::SetNonStrokingColor(color) => {
                key(ResourceCategory::Pattern, color.pattern.as_ref()?)
            }
            Operator::InlineImage(image) => {
                key(ResourceCategory::ColorSpace, image.resource_color_space()?)
            }
            Operator::BeginMarkedContentWithProps(begin) => match begin.property_list()? {
                MarkedContentProperties::Named(name) => key(ResourceCategory::Properties, name),
                MarkedContentProperties::Inline(_) => None,
            },
            _ => None,
        }
    }
}

impl ResourceBuilder {
    /// The resources that `operators` name.
    fn used_by(&self, operators: &[Operator]) -> BTreeMap<ResourceKey, UsedResource> {
        let keys = operators.iter().filter_map(ResourceKey::of);
        keys.filter_map(|key| {
            let used = UsedResource {
                category: key.category,
                value: self.get(key.category, &key.name)?.clone(),
            };
            Some((key, used))
        })
        .collect()
    }

    /// Only the resources `used`, and the color spaces that stand for those of devices.
    fn only(&self, used: &BTreeMap<ResourceKey, UsedResource>) -> Self {
        let mut resources = self.default_color_spaces();
        for (key, used) in used {
            resources.insert(key.category, key.name.clone(), used.value.clone());
        }
        resources
    }
}

/// Gives resources other names.
struct ResourceNames<'a> {
    /// The resources by the names that operators use.
    from: &'a ResourceBuilder,
    /// Receives them under names that are free.
    to: &'a mut ResourceBuilder,
}

impl ResourceNames<'_> {
    /// The operator with the new name of the resource it uses, or `None` when that is missing.
    fn rename(&mut self, operator: &Operator) -> Option<Operator> {
        let Some(ResourceKey { category, name }) = ResourceKey::of(operator) else {
            return Some(operator.clone());
        };
        let Some(resource) = self.from.get(category, &name) else {
            return match operator {
                // What ends it stays.
                Operator::BeginMarkedContentWithProps(begin) => {
                    Some(Operator::BeginMarkedContent {
                        tag: PdfName::from_bytes(begin.tag()),
                    })
                }
                _ => None,
            };
        };
        let name = self.to.add(category, resource.clone());
        let with_pattern = |color: &ColorOperands, name| ColorOperands {
            pattern: Some(name),
            ..color.clone()
        };
        Some(match operator {
            Operator::SetFont { size, .. } => Operator::SetFont { name, size: *size },
            Operator::InvokeXObject { .. } => Operator::InvokeXObject { name },
            Operator::PaintShading { .. } => Operator::PaintShading { name },
            Operator::SetGraphicsStateFromDict { .. } => {
                Operator::SetGraphicsStateFromDict { dict_name: name }
            }
            Operator::SetStrokeColorSpace { .. } => Operator::SetStrokeColorSpace { name },
            Operator::SetNonStrokingColorSpace { .. } => {
                Operator::SetNonStrokingColorSpace { name }
            }
            Operator::SetStrokingColor(color) => {
                Operator::SetStrokingColor(with_pattern(color, name))
            }
            Operator::SetNonStrokingColor(color) => {
                Operator::SetNonStrokingColor(with_pattern(color, name))
            }
            Operator::InlineImage(image) => {
                Operator::InlineImage(Arc::new(image.with_resource_color_space(name)))
            }
            Operator::BeginMarkedContentWithProps(begin) => {
                Operator::BeginMarkedContentWithProps(BeginMarkedContentWithProps::new(
                    PdfName::from_bytes(begin.tag()),
                    Some(MarkedContentProperties::Named(name)),
                ))
            }
            other => other.clone(),
        })
    }
}
