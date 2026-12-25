//! Annotations.

use pdf_annotation_core::{
    kind::AnnotationKind,
    metadata::AnnotationMetadata,
    models::{AnnotationContent, AnnotationId, NewAnnotation},
    pdf_data::FreeTextDecoration,
    style::ResolvedStyle,
    widgets::WidgetBinding,
};
use pdf_graphics::{AlphaConstant, rect::Rect};
use pdf_object_reader::{
    dictionary::Dictionary, object_id::ObjectId, object_variant::ObjectVariant,
};

use crate::{
    annotation_appearance::AnnotationAppearance,
    annotation_entries::AnnotationEntries,
    annotation_style::{
        AnnotationColor, BorderArray, BorderStyleDictionary, EdgeInsets, PointList, QuadPoints,
    },
    appearance_frame::AppearanceStreams,
    dictionary_encoder::DictionaryEncoder,
    document_assets::DocumentAssets,
    error::WriteResult,
    field_object::FieldObject,
    font::EmbeddedFont,
    form_font::{DefaultAppearanceString, FormFont},
    object_ref::ObjectRef,
    object_store::ObjectStore,
    page::Page,
    to_pdf_object::{TextString, ToPdfObject},
    widget_appearance::{WidgetAppearance, WidgetLayout},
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

/// Lets a popup name the annotation it belongs to.
impl From<ObjectRef<AnnotationObject>> for AnnotationId {
    fn from(annotation: ObjectRef<AnnotationObject>) -> Self {
        Self(annotation.id().number)
    }
}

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

    /// The entries of the annotation's dictionary.
    ///
    /// # Errors
    /// Fails when a value has no PDF representation.
    pub(crate) fn entries(&self, objects: &mut ObjectStore) -> WriteResult<Dictionary> {
        let AnnotationContent {
            style,
            text,
            payload,
            ..
        } = &self.content;
        let mut dictionary = DictionaryEncoder::new(objects);
        dictionary.name(b"Type", b"Annot");
        dictionary.name(b"Subtype", payload.subtype_name().as_bytes());
        dictionary.entry(b"Rect", &self.rect)?;
        dictionary.entry(b"P", &self.page)?;
        dictionary.entry(b"F", &i64::from(self.metadata.flags.bits()))?;
        if !text.is_empty() {
            dictionary.entry(b"Contents", &TextString(text))?;
        }
        let opacity = AlphaConstant::new(style.opacity);
        if opacity != AlphaConstant::OPAQUE {
            dictionary.entry(b"CA", &opacity.value())?;
        }
        self.describe_style(&mut dictionary)?;
        self.describe_kind(&mut dictionary)?;
        if let Some(appearance) = &self.appearance {
            dictionary.entry(b"AP", appearance)?;
            dictionary.optional(b"AS", appearance.state())?;
        }
        dictionary.optional(b"Popup", self.popup.as_ref())?;
        Ok(dictionary.into_dictionary())
    }

    /// Adds the colors and border, which each kind of annotation keeps in different entries.
    fn describe_style(&self, dictionary: &mut DictionaryEncoder<'_>) -> WriteResult<()> {
        let style = &self.content.style;
        match &self.content.payload {
            AnnotationKind::Square
            | AnnotationKind::Circle
            | AnnotationKind::Line(_)
            | AnnotationKind::Polygon(_)
            | AnnotationKind::PolyLine(_) => {
                dictionary.entry(b"C", &AnnotationColor(style.color))?;
                let interior = style.background.map(AnnotationColor);
                dictionary.optional(b"IC", interior.as_ref())?;
                dictionary.entry(b"BS", &BorderStyleDictionary(style))
            }
            AnnotationKind::Ink(_) => {
                dictionary.entry(b"C", &AnnotationColor(style.color))?;
                dictionary.entry(b"BS", &BorderStyleDictionary(style))
            }
            // The text color is part of the default appearance.
            AnnotationKind::FreeText(_) => {
                let background = style.background.map(AnnotationColor);
                dictionary.optional(b"C", background.as_ref())?;
                dictionary.entry(b"Border", &BorderArray(style))
            }
            AnnotationKind::Widget(_) => dictionary.entry(b"BS", &BorderStyleDictionary(style)),
            AnnotationKind::Link(_) => {
                let color = style.border_color.unwrap_or(style.color);
                dictionary.entry(b"C", &AnnotationColor(color))?;
                dictionary.entry(b"Border", &BorderArray(style))
            }
            _ => {
                dictionary.entry(b"C", &AnnotationColor(style.color))?;
                dictionary.entry(b"Border", &BorderArray(style))
            }
        }
    }

    /// Adds the entries only this kind of annotation has.
    fn describe_kind(&self, dictionary: &mut DictionaryEncoder<'_>) -> WriteResult<()> {
        match &self.content.payload {
            AnnotationKind::Highlight(quads)
            | AnnotationKind::Underline(quads)
            | AnnotationKind::Squiggly(quads)
            | AnnotationKind::StrikeOut(quads) => {
                dictionary.entry(b"QuadPoints", &QuadPoints(quads))
            }
            AnnotationKind::TextNote(note) => note.describe(dictionary),
            AnnotationKind::Ink(strokes) => {
                let strokes: Vec<_> = strokes.iter().map(|path| PointList(&path.points)).collect();
                dictionary.entry(b"InkList", strokes.as_slice())
            }
            AnnotationKind::Widget(_) => self.describe_widget(dictionary),
            AnnotationKind::FreeText(decoration) => self.describe_free_text(decoration, dictionary),
            AnnotationKind::Link(link) => link.describe(dictionary),
            AnnotationKind::Line(path) => {
                dictionary.entry(b"L", &PointList(&path.vertices.points))?;
                path.describe(dictionary)
            }
            AnnotationKind::Polygon(path) | AnnotationKind::PolyLine(path) => {
                dictionary.entry(b"Vertices", &PointList(&path.vertices.points))?;
                path.describe(dictionary)
            }
            AnnotationKind::Stamp(name) => {
                dictionary.optional_name(b"Name", Some(&**name).filter(|name| !name.is_empty()));
                Ok(())
            }
            AnnotationKind::Caret(caret) => caret.describe(dictionary),
            AnnotationKind::Popup { open, .. } => {
                if let Some(parent) = self.parent {
                    dictionary.object(b"Parent", ObjectVariant::Reference(parent));
                }
                dictionary.entry(b"Open", open)
            }
            _ => Ok(()),
        }
    }

    /// Adds the entries of free text.
    fn describe_free_text(
        &self,
        decoration: &FreeTextDecoration,
        dictionary: &mut DictionaryEncoder<'_>,
    ) -> WriteResult<()> {
        let style = &self.content.style;
        let appearance = DefaultAppearanceString {
            font: FormFont::of_text(style),
            size: style.font_size,
            color: style.color,
        };
        dictionary.entry(b"DA", &appearance)?;
        dictionary.entry(b"Q", &style.alignment)?;
        if let Some(bounds) = self.content.bounds
            && bounds != self.rect
        {
            // The callout reaches beyond the box of the text.
            let insets = Rect {
                left: bounds.left - self.rect.left,
                top: self.rect.bottom - bounds.bottom,
                right: self.rect.right - bounds.right,
                bottom: bounds.top - self.rect.top,
            };
            dictionary.entry(b"RD", &EdgeInsets(insets))?;
        }
        decoration.describe(dictionary)
    }

    /// Adds the entries of a widget.
    fn describe_widget(&self, dictionary: &mut DictionaryEncoder<'_>) -> WriteResult<()> {
        let Some(field) = &self.field else {
            return Ok(());
        };
        let style = &self.content.style;
        dictionary.entry(b"Parent", &field.reference)?;
        dictionary.entry(
            b"MK",
            &AppearanceCharacteristics {
                style,
                caption: field.caption.as_deref(),
            },
        )?;
        let appearance = DefaultAppearanceString {
            font: field.font,
            size: field.font.default_size(style),
            color: style.color,
        };
        dictionary.entry(b"DA", &appearance)?;
        dictionary.entry(b"Q", &style.alignment)?;
        dictionary.optional(b"A", self.metadata.action.as_deref())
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
    fn to_pdf_object(&self, objects: &mut ObjectStore) -> WriteResult<ObjectVariant> {
        let mut dictionary = DictionaryEncoder::new(objects);
        let border = self.style.border_color.map(AnnotationColor);
        dictionary.optional(b"BC", border.as_ref())?;
        let background = self.style.background.map(AnnotationColor);
        dictionary.optional(b"BG", background.as_ref())?;
        dictionary.optional(b"CA", self.caption.map(TextString).as_ref())?;
        Ok(dictionary.finish())
    }
}

impl ToPdfObject for AnnotationObject {
    fn to_pdf_object(&self, objects: &mut ObjectStore) -> WriteResult<ObjectVariant> {
        self.entries(objects).map(ObjectVariant::Dictionary)
    }
}
