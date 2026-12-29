//! Annotations.

use pdf_annotation_core::{
    encode_style_entries::StyleEntries,
    kind::AnnotationKind,
    metadata::AnnotationMetadata,
    models::{AnnotationContent, NewAnnotation},
    widgets::WidgetBinding,
};
use pdf_font_embedding::EmbeddedFont;
use pdf_graphics::rect::Rect;
use pdf_object_reader::{object_id::ObjectId, object_variant::ObjectVariant};
use pdf_object_writer::{
    DictionaryEncoder, ObjectRef, ObjectStore, ObjectWriteResult, TextString, ToPdfEntries,
    ToPdfObject,
};

use crate::{
    annotation_appearance::AnnotationAppearance,
    appearance_frame::AppearanceStreams,
    document_assets::DocumentAssets,
    error::WriteResult,
    field_object::FieldObject,
    free_text_entries::FreeTextEntries,
    page::Page,
    widget_appearance::{WidgetAppearance, WidgetLayout},
    widget_entries::{DisplayedField, WidgetEntries},
};

/// An annotation with the objects it is connected to.
#[derive(Debug, Clone)]
pub struct AnnotationObject {
    /// The page the annotation is on.
    page: ObjectRef<Page>,
    /// The annotation's flags and action.
    metadata: AnnotationMetadata,
    /// What the annotation is and shows.
    content: AnnotationContent,
    /// The rectangle the appearance fills, which includes strokes reaching beyond the
    /// content's bounds.
    rect: Rect,
    /// The appearance viewers draw.
    pub(crate) appearance: Option<AppearanceStreams>,
    /// The field a widget displays.
    pub(crate) field: Option<DisplayedField>,
    /// The annotation a popup belongs to.
    pub(crate) parent: Option<ObjectId>,
    /// The popup showing the annotation's text.
    pub(crate) popup: Option<ObjectRef<AnnotationObject>>,
}

impl AnnotationObject {
    /// Creates an annotation on `page` whose appearance fills `rect`.
    pub(crate) fn new(annotation: &NewAnnotation, page: ObjectRef<Page>, rect: Rect) -> Self {
        Self {
            page,
            metadata: annotation.metadata.clone(),
            content: annotation.content.clone(),
            rect,
            appearance: None,
            field: None,
            parent: None,
            popup: None,
        }
    }

    /// Creates an annotation that stands on its own, with a generated appearance whose text
    /// is drawn in `font`.
    ///
    /// # Errors
    /// Fails when nothing states where the annotation is, or it has text but no font.
    pub(crate) fn drawn(
        annotation: &NewAnnotation,
        page: ObjectRef<Page>,
        font: Option<ObjectRef<EmbeddedFont>>,
        assets: &mut DocumentAssets,
    ) -> WriteResult<Self> {
        let appearance = AnnotationAppearance::new(&annotation.content, font)?;
        let mut object = Self::new(annotation, page, appearance.rect());
        object.appearance = appearance.draw(assets)?;
        Ok(object)
    }

    /// Creates a widget that displays `field` as `binding` says.
    ///
    /// # Errors
    /// Fails when the field has nothing the binding names, or its value is text but there is
    /// no font.
    pub(crate) fn widget(
        annotation: &NewAnnotation,
        binding: WidgetBinding,
        field: &FieldObject,
        page: ObjectRef<Page>,
        font: Option<ObjectRef<EmbeddedFont>>,
        assets: &mut DocumentAssets,
    ) -> WriteResult<Self> {
        binding.check_target(&field.field)?;
        let content = &annotation.content;
        let bounds = content.bounds()?;
        let appearance = WidgetAppearance {
            kind: &field.field.definition.content,
            state: field.states.of(binding),
            style: &content.style,
            bounds,
            layout: WidgetLayout::default(),
            font,
        };
        let mut object = Self::new(annotation, page, bounds);
        object.appearance = Some(appearance.draw(assets)?);
        object.field = Some(DisplayedField::new(field, &content.style));
        Ok(object)
    }

    /// Creates a popup of the annotation `parent`, if it belongs to one.
    ///
    /// # Errors
    /// Fails when nothing states where the popup is.
    pub(crate) fn popup(
        annotation: &NewAnnotation,
        page: ObjectRef<Page>,
        parent: Option<ObjectId>,
    ) -> WriteResult<Self> {
        let mut object = Self::new(annotation, page, annotation.content.bounds()?);
        object.parent = parent;
        Ok(object)
    }

    /// Whether the annotation can have a popup on `page`.
    pub(crate) fn accepts_popup_on(&self, page: ObjectRef<Page>) -> bool {
        self.page == page && !matches!(self.content.payload, AnnotationKind::Popup { .. })
    }
}

impl ToPdfEntries for AnnotationObject {
    fn describe(&self, dictionary: &mut DictionaryEncoder<'_>) -> ObjectWriteResult<()> {
        let AnnotationContent {
            bounds,
            style,
            text,
            payload,
        } = &self.content;
        dictionary.name(b"Type", b"Annot");
        dictionary.name(b"Subtype", payload.subtype_name().as_bytes());
        dictionary.entry(b"Rect", &self.rect)?;
        dictionary.entry(b"P", &self.page)?;
        dictionary.entry(b"F", &i64::from(self.metadata.flags.bits()))?;
        if !text.is_empty() {
            dictionary.entry(b"Contents", &TextString(text))?;
        }
        let colors_and_border = StyleEntries {
            style,
            kind: payload,
        };
        colors_and_border.describe(dictionary)?;
        payload.describe(dictionary)?;
        if matches!(payload, AnnotationKind::FreeText(_)) {
            let text = FreeTextEntries {
                style,
                bounds: *bounds,
                rect: self.rect,
            };
            text.describe(dictionary)?;
        }
        if let Some(field) = &self.field {
            let widget = WidgetEntries {
                field,
                style,
                action: self.metadata.action.as_deref(),
            };
            widget.describe(dictionary)?;
        }
        dictionary.optional(b"Parent", self.parent)?;
        if let Some(appearance) = &self.appearance {
            dictionary.entry(b"AP", appearance)?;
            dictionary.optional(b"AS", appearance.state())?;
        }
        dictionary.optional(b"Popup", self.popup)
    }
}

impl ToPdfObject for AnnotationObject {
    fn to_pdf_object(&self, objects: &mut ObjectStore) -> ObjectWriteResult<ObjectVariant> {
        let mut dictionary = DictionaryEncoder::new(objects);
        self.describe(&mut dictionary)?;
        Ok(dictionary.finish())
    }
}
