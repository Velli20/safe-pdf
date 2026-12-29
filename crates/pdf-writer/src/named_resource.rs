//! The resources that operators name.

use std::sync::Arc;

use pdf_color_space::color_space::ColorSpace;
use pdf_content_stream_operators::{
    marked_content_operators::MarkedContentProperties, variants::PdfOperatorVariant as Operator,
};
use pdf_object_reader::pdf_name::PdfName;

use crate::resource_builder::ResourceCategory;

/// The name of a resource in an operator that uses it.
pub(crate) struct NamedResource<'a> {
    /// What the resource is.
    pub(crate) category: ResourceCategory,
    /// Its name, which can be changed.
    pub(crate) name: &'a mut PdfName,
}

impl<'a> NamedResource<'a> {
    /// The resource that `operator` names, if it names one.
    pub(crate) fn of(operator: &'a mut Operator) -> Option<Self> {
        let named = |category, name| Some(Self { category, name });
        match operator {
            Operator::SetFont { name, .. } => named(ResourceCategory::Font, name),
            Operator::InvokeXObject { name } => named(ResourceCategory::XObject, name),
            Operator::PaintShading { name } => named(ResourceCategory::Shading, name),
            Operator::SetGraphicsStateFromDict { dict_name } => {
                named(ResourceCategory::GraphicsState, dict_name)
            }
            Operator::SetStrokeColorSpace { name }
            | Operator::SetNonStrokingColorSpace { name }
                if ColorSpace::from_reserved_name(name.as_bytes()).is_none() =>
            {
                named(ResourceCategory::ColorSpace, name)
            }
            Operator::SetStrokingColor(color) | Operator::SetNonStrokingColor(color) => {
                named(ResourceCategory::Pattern, color.pattern.as_mut()?)
            }
            Operator::InlineImage(image) => {
                let name = Arc::make_mut(image).resource_color_space_mut()?;
                named(ResourceCategory::ColorSpace, name)
            }
            Operator::BeginMarkedContentWithProps(begin) => match begin.property_list_mut()? {
                MarkedContentProperties::Named(name) => named(ResourceCategory::Properties, name),
                MarkedContentProperties::Inline(_) => None,
            },
            _ => None,
        }
    }
}
