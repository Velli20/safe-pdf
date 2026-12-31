//! Decodes page annotation dictionaries directly into owned Core source data.
//!
//! Parsing is strict for entries that are present, so a malformed value fails the
//! annotation, which `/Annots` then skips. Descriptive or best-effort entries
//! (`/Contents`, `/Border`, the `/AP` down appearance and appearance states that are not
//! streams) are read leniently instead. Referenced resources are retained as leaves,
//! never fetched.
//!
//! Borders are also encoded here, beside their decoders.
use crate::metadata::AnnotationFlags;
use crate::pdf_data::{
    AnnotationBorder, AppearanceCharacteristics, AppearanceDictionary, AppearanceState,
    AppearanceStreams, BorderEffect, BorderEffectStyle, BorderStyle, BorderStyleName,
    PageAnnotations, SourceAnnotation,
};
use pdf_graphics::DashPattern;
use pdf_object_reader::pdf_name::PdfName;
use pdf_object_reader::{
    FromPdfObject, LazyHandle, ObjectAccess, ObjectContext, ObjectReadError, ReadResult,
    object_kind::ObjectKind, object_variant::ObjectVariant,
};
use pdf_object_writer::{DictionaryEncoder, ObjectStore, ObjectWriteResult, ToPdfObject};
use pdf_resources::form::FormXObject;

impl FromPdfObject for SourceAnnotation {
    fn from_pdf_object(
        mut context: ObjectContext<'_, impl ObjectAccess + ?Sized>,
    ) -> ReadResult<Self> {
        // `/Type`, nominally `/Annot`, is not checked: its place in `/Annots` and its
        // `/Subtype` identify the dictionary.
        let kind = context.reborrow().decode()?;
        let mut dictionary = context.dictionary()?;
        Ok(Self {
            object_number: dictionary.object_number(),
            opacity: dictionary.optional(b"CA")?.unwrap_or_default(),
            subtype: dictionary.required(b"Subtype")?,
            // The source edges are kept as-is so inverted rectangles survive decoding.
            rect: dictionary.optional(b"Rect")?,
            // `/Contents` is descriptive text only, so a malformed value (e.g. an integer)
            // is treated as absent rather than rejecting the annotation.
            contents: dictionary.lenient(b"Contents"),
            name: dictionary.optional(b"NM")?,
            flags: dictionary.optional(b"F")?,
            appearance: dictionary.optional(b"AP")?,
            appearance_state: dictionary.optional(b"AS")?,
            // A malformed `/Border` (e.g. an empty array) is treated as absent, so the
            // default border applies.
            border: dictionary.lenient(b"Border"),
            color: dictionary.optional(b"C")?,
            struct_parent: dictionary.optional(b"StructParent")?,
            optional_content: dictionary.optional(b"OC")?,
            kind,
        })
    }
}

/// Reads a page's `/Annots` array, skipping entries that do not decode as an annotation:
/// stale entries resolving to null (ISO 32000 §7.3.10), non-dictionaries, dictionaries
/// without a `/Subtype`, and annotations with a malformed entry.
impl FromPdfObject for PageAnnotations {
    fn from_pdf_object(context: ObjectContext<'_, impl ObjectAccess + ?Sized>) -> ReadResult<Self> {
        Ok(Self(context.array()?.lenient_all()))
    }
}

/// Reads `/F` annotation flags, retaining bits unknown to this version.
impl FromPdfObject for AnnotationFlags {
    fn from_pdf_object(context: ObjectContext<'_, impl ObjectAccess + ?Sized>) -> ReadResult<Self> {
        Ok(Self::from_bits_retain(context.decode()?))
    }
}

/// Reads an `/AP` appearance dictionary.
impl FromPdfObject for AppearanceDictionary {
    fn from_pdf_object(context: ObjectContext<'_, impl ObjectAccess + ?Sized>) -> ReadResult<Self> {
        let mut appearance = context.dictionary()?;
        Ok(Self {
            normal: appearance.optional(b"N")?,
            // A malformed down appearance only loses the pressed look.
            down: appearance.lenient(b"D"),
        })
    }
}

/// Reads an `/AP` entry: one stream, or a dictionary of state streams.
///
/// A state that is null or not a stream (e.g. a name) has no appearance and is skipped.
impl FromPdfObject for AppearanceStreams {
    fn from_pdf_object(context: ObjectContext<'_, impl ObjectAccess + ?Sized>) -> ReadResult<Self> {
        let ObjectVariant::Dictionary(_) = context.object() else {
            let AppearanceForm(form) = context.decode()?;
            return Ok(Self::Stream(form));
        };
        let mut states = context.dictionary()?;
        Ok(Self::States(
            states
                .keys()
                .filter_map(|name| {
                    let AppearanceForm(stream) = states.lenient(name)?;
                    Some(AppearanceState {
                        name: PdfName::from_bytes(name),
                        stream,
                    })
                })
                .collect(),
        ))
    }
}

/// An appearance stream, kept as its form XObject to decode when it is drawn.
///
/// Only a stream is an appearance; any other object is a type mismatch.
struct AppearanceForm(LazyHandle<FormXObject>);

impl FromPdfObject for AppearanceForm {
    fn from_pdf_object(context: ObjectContext<'_, impl ObjectAccess + ?Sized>) -> ReadResult<Self> {
        match context.object().kind() {
            ObjectKind::Stream => context.lazy().map(Self),
            actual => Err(ObjectReadError::TypeMismatch {
                expected: ObjectKind::Stream,
                actual,
            }),
        }
    }
}

/// Reads a widget's `/MK` appearance characteristics dictionary.
impl FromPdfObject for AppearanceCharacteristics {
    fn from_pdf_object(context: ObjectContext<'_, impl ObjectAccess + ?Sized>) -> ReadResult<Self> {
        let mut dictionary = context.dictionary()?;
        Ok(Self {
            rotation: dictionary.optional(b"R")?,
            border_color: dictionary.optional(b"BC")?,
            background_color: dictionary.optional(b"BG")?,
            normal_caption: dictionary.optional(b"CA")?,
            rollover_caption: dictionary.optional(b"RC")?,
            alternate_caption: dictionary.optional(b"AC")?,
        })
    }
}

/// Reads a `/Border` array `[horizontal_radius vertical_radius width dash_array?]`. Some
/// writers flatten the dash array into the `/Border` array itself.
impl FromPdfObject for AnnotationBorder {
    fn from_pdf_object(context: ObjectContext<'_, impl ObjectAccess + ?Sized>) -> ReadResult<Self> {
        let mut array = context.array()?;
        let [horizontal_radius, vertical_radius, width] = array.read_array()?;
        // `/Border` carries no dash phase.
        let dash_pattern = DashPattern::new(array.read_flattened_from(3)?, 0.0)?;
        Ok(Self {
            horizontal_radius,
            vertical_radius,
            width,
            dash_pattern,
        })
    }
}

impl ToPdfObject for AnnotationBorder {
    fn to_pdf_object(&self, objects: &mut ObjectStore) -> ObjectWriteResult<ObjectVariant> {
        let mut array = vec![
            self.horizontal_radius.to_pdf_object(objects)?,
            self.vertical_radius.to_pdf_object(objects)?,
            self.width.to_pdf_object(objects)?,
        ];
        if let Some(dash_pattern) = &self.dash_pattern {
            array.push(dash_pattern.to_pdf_object(objects)?);
        }
        Ok(ObjectVariant::Array(array.into()))
    }
}

/// Reads a `/BS` border style dictionary. A malformed or empty `/D` is treated as absent,
/// so a dashed border keeps the default dash.
impl FromPdfObject for BorderStyle {
    fn from_pdf_object(context: ObjectContext<'_, impl ObjectAccess + ?Sized>) -> ReadResult<Self> {
        let mut dictionary = context.dictionary()?;
        Ok(Self {
            width: dictionary.optional(b"W")?,
            style: dictionary.optional(b"S")?,
            dash_pattern: dictionary.lenient(b"D"),
        })
    }
}

impl ToPdfObject for BorderStyle {
    fn to_pdf_object(&self, objects: &mut ObjectStore) -> ObjectWriteResult<ObjectVariant> {
        let mut dictionary = DictionaryEncoder::new(objects);
        dictionary.optional(b"W", self.width)?;
        dictionary.optional(b"S", self.style.as_ref())?;
        dictionary.optional(b"D", self.dash_pattern.as_ref())?;
        Ok(dictionary.finish())
    }
}

/// Reads a `/BE` border effect dictionary.
impl FromPdfObject for BorderEffect {
    fn from_pdf_object(context: ObjectContext<'_, impl ObjectAccess + ?Sized>) -> ReadResult<Self> {
        let mut dictionary = context.dictionary()?;
        Ok(Self {
            style: dictionary.optional(b"S")?,
            intensity: dictionary.optional(b"I")?,
        })
    }
}

impl ToPdfObject for BorderEffect {
    fn to_pdf_object(&self, objects: &mut ObjectStore) -> ObjectWriteResult<ObjectVariant> {
        let mut dictionary = DictionaryEncoder::new(objects);
        dictionary.optional(b"S", self.style.as_ref())?;
        dictionary.optional(b"I", self.intensity.as_ref())?;
        Ok(dictionary.finish())
    }
}

/// Reads a `/BS` `/S` border style name, preserving unknown names.
impl FromPdfObject for BorderStyleName {
    fn from_pdf_object(context: ObjectContext<'_, impl ObjectAccess + ?Sized>) -> ReadResult<Self> {
        let name = context.decode::<PdfName>()?;
        Ok(match &*name {
            b"S" => Self::Solid,
            b"D" => Self::Dashed,
            b"B" => Self::Beveled,
            b"I" => Self::Inset,
            b"U" => Self::Underline,
            other => Self::Unknown(Vec::from(other)),
        })
    }
}

impl ToPdfObject for BorderStyleName {
    fn to_pdf_object(&self, _objects: &mut ObjectStore) -> ObjectWriteResult<ObjectVariant> {
        Ok(ObjectVariant::name_from_bytes(match self {
            Self::Solid => b"S",
            Self::Dashed => b"D",
            Self::Beveled => b"B",
            Self::Inset => b"I",
            Self::Underline => b"U",
            Self::Unknown(name) => name,
        }))
    }
}

/// Reads a `/BE` `/S` border effect name, preserving unknown names.
impl FromPdfObject for BorderEffectStyle {
    fn from_pdf_object(context: ObjectContext<'_, impl ObjectAccess + ?Sized>) -> ReadResult<Self> {
        let name = context.decode::<PdfName>()?;
        Ok(match &*name {
            b"S" => Self::None,
            b"C" => Self::Cloudy,
            other => Self::Unknown(Vec::from(other)),
        })
    }
}

impl ToPdfObject for BorderEffectStyle {
    fn to_pdf_object(&self, _objects: &mut ObjectStore) -> ObjectWriteResult<ObjectVariant> {
        Ok(ObjectVariant::name_from_bytes(match self {
            Self::None => b"S",
            Self::Cloudy => b"C",
            Self::Unknown(name) => name,
        }))
    }
}

#[cfg(test)]
mod tests {
    use crate::pdf_data::{AppearanceStreams, SourceAnnotation};
    use pdf_object_reader::{
        Dictionary, EmptySource, ObjectReader, StreamObject, object_variant::ObjectVariant,
        pdf_array::PdfArray, pdf_string::PdfString, string_kind::StringKind,
    };

    #[test]
    fn malformed_border_and_name_appearance_state_are_skipped() {
        let name = |bytes: &[u8]| PdfString::from(bytes, StringKind::Name);
        let on = StreamObject::new(2, 0, Dictionary::from_entries([]), b"q Q".to_vec());
        let widget = ObjectVariant::Dictionary(Dictionary::from_entries([
            (b"Subtype".as_slice(), name(b"Widget")),
            (b"FT".as_slice(), name(b"Btn")),
            (
                b"Border".as_slice(),
                ObjectVariant::Array(PdfArray::new([])),
            ),
            (
                b"AP".as_slice(),
                ObjectVariant::Dictionary(Dictionary::from_entries([(
                    b"N".as_slice(),
                    ObjectVariant::Dictionary(Dictionary::from_entries([
                        (b"On".as_slice(), ObjectVariant::Stream(on)),
                        (b"Off".as_slice(), name(b"Foo")),
                    ])),
                )])),
            ),
        ]));

        let source: SourceAnnotation = ObjectReader::new(EmptySource).read(&widget).unwrap();

        assert!(source.border.is_none());
        let names: Vec<&[u8]> = match source.appearance.as_ref().and_then(|a| a.normal.as_ref()) {
            Some(AppearanceStreams::States(states)) => {
                states.iter().map(|state| state.name.as_ref()).collect()
            }
            _ => Vec::new(),
        };
        assert_eq!(names, [b"On".as_slice()]);
    }
}
