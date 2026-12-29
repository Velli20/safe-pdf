//! What widget annotations say about the fields they display.

use pdf_annotation_core::{
    encode_styles::AnnotationColor, pdf_data::AnnotationAction, style::ResolvedStyle,
};
use pdf_object_reader::object_variant::ObjectVariant;
use pdf_object_writer::{
    DictionaryEncoder, ObjectRef, ObjectStore, ObjectWriteResult, TextString, ToPdfEntries,
    ToPdfObject,
};

use crate::{
    field_object::FieldObject,
    form_font::{FormFont, VariableTextEntries},
};

/// What a widget says about the field it displays.
#[derive(Debug, Clone)]
pub(crate) struct DisplayedField {
    /// The field.
    reference: ObjectRef<FieldObject>,
    /// The caption of a button.
    caption: Option<String>,
    /// The font viewers draw a changed value with.
    font: FormFont,
}

impl DisplayedField {
    /// Describes `field` to a widget with the style `style`.
    pub(crate) fn new(field: &FieldObject, style: &ResolvedStyle) -> Self {
        let kind = &field.field.definition.content;
        Self {
            reference: field.reference,
            caption: field.caption().map(str::to_owned),
            font: FormFont::of_field(kind, style),
        }
    }
}

/// The entries that connect a widget to its field and let viewers redraw it.
pub(crate) struct WidgetEntries<'a> {
    /// The field the widget displays.
    pub(crate) field: &'a DisplayedField,
    /// The widget's style.
    pub(crate) style: &'a ResolvedStyle,
    /// What activating the widget does.
    pub(crate) action: Option<&'a AnnotationAction>,
}

impl ToPdfEntries for WidgetEntries<'_> {
    fn describe(&self, dictionary: &mut DictionaryEncoder<'_>) -> ObjectWriteResult<()> {
        let Self {
            field,
            style,
            action,
        } = self;
        dictionary.entry(b"Parent", &field.reference)?;
        dictionary.entry(
            b"MK",
            &AppearanceCharacteristics {
                style,
                caption: field.caption.as_deref(),
            },
        )?;
        let text = VariableTextEntries {
            font: field.font,
            style,
        };
        text.describe(dictionary)?;
        dictionary.optional(b"A", *action)
    }
}

/// The colors and caption viewers redraw a widget with.
struct AppearanceCharacteristics<'a> {
    /// The widget's style.
    style: &'a ResolvedStyle,
    /// The caption of a button.
    caption: Option<&'a str>,
}

impl ToPdfObject for AppearanceCharacteristics<'_> {
    fn to_pdf_object(&self, objects: &mut ObjectStore) -> ObjectWriteResult<ObjectVariant> {
        let mut dictionary = DictionaryEncoder::new(objects);
        dictionary.optional(b"BC", self.style.border_color.map(AnnotationColor))?;
        dictionary.optional(b"BG", self.style.background.map(AnnotationColor))?;
        dictionary.optional(b"CA", self.caption.map(TextString))?;
        Ok(dictionary.finish())
    }
}
