//! Operators taken over from content with other resources.

use std::sync::Arc;

use pdf_color_space::color_space::ColorSpace;
use pdf_content_stream_operators::{
    marked_content_operators::MarkedContentProperties, variants::PdfOperatorVariant as Operator,
};
use pdf_image::InlineImage;
use pdf_object_reader::pdf_name::PdfName;

use crate::resource_builder::{ResourceBuilder, ResourceCategory};

impl ResourceBuilder {
    /// Takes over the resource that `operator` names in `source`, if it names one, and makes the
    /// operator name it here. Returns whether the operator has an effect, which it does not when
    /// its resource is missing.
    pub(crate) fn adopt_operator(&mut self, operator: &mut Operator, source: &Self) -> bool {
        match operator {
            Operator::SetFont { name, .. } => self.adopt(ResourceCategory::Font, name, source),
            Operator::InvokeXObject { name } => self.adopt(ResourceCategory::XObject, name, source),
            Operator::PaintShading { name } => self.adopt(ResourceCategory::Shading, name, source),
            Operator::SetGraphicsStateFromDict { dict_name } => {
                self.adopt(ResourceCategory::GraphicsState, dict_name, source)
            }
            Operator::SetStrokeColorSpace { name }
            | Operator::SetNonStrokingColorSpace { name }
                if ColorSpace::from_reserved_name(name.as_bytes()).is_none() =>
            {
                self.adopt(ResourceCategory::ColorSpace, name, source)
            }
            Operator::SetStrokingColor(color) | Operator::SetNonStrokingColor(color) => {
                let Some(name) = &mut color.pattern else {
                    return true;
                };
                self.adopt(ResourceCategory::Pattern, name, source)
            }
            // Others are not copied, which changing a shared one does.
            Operator::InlineImage(image)
                if matches!(**image, InlineImage::ResourceColorSpace { .. }) =>
            {
                let Some(name) = Arc::make_mut(image).resource_color_space_mut() else {
                    return true;
                };
                self.adopt(ResourceCategory::ColorSpace, name, source)
            }
            Operator::BeginMarkedContentWithProps(begin) => {
                let Some(MarkedContentProperties::Named(name)) = begin.property_list_mut() else {
                    return true;
                };
                if !self.adopt(ResourceCategory::Properties, name, source) {
                    // What ends it stays.
                    let tag = PdfName::from_bytes(begin.tag());
                    *operator = Operator::BeginMarkedContent { tag };
                }
                true
            }
            _ => true,
        }
    }
}
