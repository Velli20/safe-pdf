//! Widget decoding, including field properties inherited through `/Parent`.
use std::sync::Arc;

use crate::error::SourceDecodeError;
use crate::pdf_data::{
    DefaultAppearance, FieldActions, FieldScript, WidgetAnnotation, WidgetChoiceOption,
    WidgetFieldFlags, WidgetFieldValue,
};
use crate::style::Alignment;
use pdf_object_reader::{
    FromPdfObject, ObjectAccess, ObjectContext, ReadResult, object_id::ObjectId,
    object_variant::ObjectVariant, pdf_name::PdfName,
};

impl FromPdfObject for WidgetAnnotation {
    fn from_pdf_object(
        mut context: ObjectContext<'_, impl ObjectAccess + ?Sized>,
    ) -> ReadResult<Self> {
        let fields: FieldProperties = context.reborrow().decode()?;
        let mut dictionary = context.dictionary()?;
        Ok(Self {
            // A merged field/widget with its own partial name is a terminal field. Its
            // Parent may be a nonterminal name-tree node, not the owner of a shared value;
            // grouping by that parent merges siblings.
            field_id: if dictionary.contains(b"T") {
                dictionary.object_number()
            } else {
                dictionary.reference(b"Parent").map(ObjectId::number)
            },
            field_type: fields.field_type,
            field_name: fields.field_name,
            partial_names: fields.partial_names,
            alternate_name: fields.alternate_name,
            mapping_name: fields.mapping_name,
            field_flags: fields.field_flags,
            value: fields.value,
            default_value: fields.default_value,
            default_appearance: fields.default_appearance,
            quadding: fields.quadding,
            max_length: fields.max_length,
            options: fields.options,
            selected_indices: fields.selected_indices,
            top_index: fields.top_index,
            appearance_characteristics: dictionary.optional(b"MK")?,
            border_style: dictionary.optional(b"BS")?,
            action: dictionary.optional(b"A")?,
            additional_actions: dictionary.optional(b"AA")?,
            field_actions: fields.actions,
        })
    }
}

/// Field entries a widget may inherit from its `/Parent` chain.
#[derive(Default)]
struct FieldProperties {
    field_type: Option<Arc<[u8]>>,
    field_name: Option<Arc<[u8]>>,
    partial_names: Vec<Arc<[u8]>>,
    alternate_name: Option<Arc<[u8]>>,
    mapping_name: Option<Arc<[u8]>>,
    field_flags: Option<WidgetFieldFlags>,
    value: Option<WidgetFieldValue>,
    default_value: Option<WidgetFieldValue>,
    default_appearance: Option<DefaultAppearance>,
    quadding: Option<Alignment>,
    max_length: Option<u32>,
    options: Option<Vec<WidgetChoiceOption>>,
    selected_indices: Option<Vec<u32>>,
    top_index: Option<u32>,
    /// The actions of the field itself, which those below a group do not inherit.
    actions: Option<FieldActions>,
}

/// Reads the field entries of a widget or field node, inheriting each absent entry from
/// its `/Parent` chain; nearer nodes win. A cyclic `/Parent` chain ends at the repeated node.
impl FromPdfObject for FieldProperties {
    fn from_pdf_object(context: ObjectContext<'_, impl ObjectAccess + ?Sized>) -> ReadResult<Self> {
        let mut dictionary = context.dictionary()?;
        let parent = dictionary.inherited::<Self>(b"Parent")?.unwrap_or_default();
        let field_name = dictionary.optional::<Arc<[u8]>>(b"T")?;
        let mut partial_names = parent.partial_names;
        partial_names.extend(field_name.clone());
        // A widget without a name of its own displays the field above.
        let field_actions = parent.actions.filter(|_| field_name.is_none());
        let actions = match (dictionary.lenient::<FieldActions>(b"AA"), field_actions) {
            (Some(own), Some(field)) => Some(own.or(field)),
            (own, field) => own.or(field),
        };

        Ok(Self {
            field_type: dictionary.optional(b"FT")?.or(parent.field_type),
            partial_names,
            field_name: field_name.or(parent.field_name),
            alternate_name: dictionary.optional(b"TU")?.or(parent.alternate_name),
            mapping_name: dictionary.optional(b"TM")?.or(parent.mapping_name),
            field_flags: dictionary.optional(b"Ff")?.or(parent.field_flags),
            value: dictionary.optional(b"V")?.or(parent.value),
            default_value: dictionary.optional(b"DV")?.or(parent.default_value),
            default_appearance: dictionary.optional(b"DA")?.or(parent.default_appearance),
            quadding: dictionary.optional(b"Q")?.or(parent.quadding),
            max_length: dictionary.optional(b"MaxLen")?.or(parent.max_length),
            options: dictionary.optional(b"Opt")?.or(parent.options),
            selected_indices: dictionary.optional(b"I")?.or(parent.selected_indices),
            top_index: dictionary.optional(b"TI")?.or(parent.top_index),
            actions,
        })
    }
}

impl FieldActions {
    /// These actions, with those in `field` where there are none.
    fn or(self, field: Self) -> Self {
        Self {
            keystroke: self.keystroke.or(field.keystroke),
            format: self.format.or(field.format),
            validate: self.validate.or(field.validate),
            calculate: self.calculate.or(field.calculate),
        }
    }
}

/// Reads the actions of an `/AA` dictionary that apply to the value of a field.
impl FromPdfObject for FieldActions {
    fn from_pdf_object(context: ObjectContext<'_, impl ObjectAccess + ?Sized>) -> ReadResult<Self> {
        let mut actions = context.dictionary()?;
        Ok(Self {
            keystroke: actions.optional(b"K")?,
            format: actions.optional(b"F")?,
            validate: actions.optional(b"V")?,
            calculate: actions.optional(b"C")?,
        })
    }
}

/// Reads an action, whatever it is. Only a script that is followed by no other action is told
/// apart.
impl FromPdfObject for FieldScript {
    fn from_pdf_object(context: ObjectContext<'_, impl ObjectAccess + ?Sized>) -> ReadResult<Self> {
        let Ok(mut action) = context.dictionary() else {
            return Ok(Self::Other);
        };
        let kind: Option<PdfName> = action.lenient(b"S");
        let is_script = kind.is_some_and(|kind| kind.as_bytes() == b"JavaScript");
        if !is_script || action.contains(b"Next") {
            return Ok(Self::Other);
        }
        let script: Option<ScriptText> = action.lenient(b"JS");
        Ok(script.map_or(Self::Other, |script| Self::Script(script.0)))
    }
}

/// The text of a script, which a string or a stream holds.
struct ScriptText(Arc<[u8]>);

impl FromPdfObject for ScriptText {
    fn from_pdf_object(
        mut context: ObjectContext<'_, impl ObjectAccess + ?Sized>,
    ) -> ReadResult<Self> {
        if let Ok(stream) = context.reborrow().stream() {
            return Ok(Self(stream.stream().raw_data().into()));
        }
        Ok(Self(context.decode()?))
    }
}

/// Reads `/Ff` field flags, retaining bits unknown to this version.
impl FromPdfObject for WidgetFieldFlags {
    fn from_pdf_object(context: ObjectContext<'_, impl ObjectAccess + ?Sized>) -> ReadResult<Self> {
        Ok(Self::from_bits_retain(context.decode()?))
    }
}

/// Reads one `/Opt` entry: a single string, or an `[export display]` pair.
impl FromPdfObject for WidgetChoiceOption {
    fn from_pdf_object(context: ObjectContext<'_, impl ObjectAccess + ?Sized>) -> ReadResult<Self> {
        if !context.object().is_array() {
            let bytes = context.decode::<Arc<[u8]>>()?;
            return Ok(Self {
                export_value: Arc::clone(&bytes),
                display_value: bytes,
            });
        }
        let mut pair = context.array()?;
        if pair.array().len() != 2 {
            return Err(SourceDecodeError::InvalidEntry {
                entry: b"Opt",
                reason: "expected each option pair to contain an export and display value"
                    .to_owned(),
            }
            .into());
        }
        Ok(Self {
            export_value: pair.at(0)?,
            display_value: pair.at(1)?,
        })
    }
}

/// Reads a `/V` or `/DV` field value; dictionary values are recorded without their contents.
impl FromPdfObject for WidgetFieldValue {
    fn from_pdf_object(context: ObjectContext<'_, impl ObjectAccess + ?Sized>) -> ReadResult<Self> {
        match context.object() {
            ObjectVariant::String(bytes) => Ok(Self::Bytes(bytes.bytes.to_shared())),
            ObjectVariant::Dictionary(_) | ObjectVariant::Stream(_) => Ok(Self::Dictionary),
            ObjectVariant::Array(_) => context.array()?.read_all().map(Self::Array),
            ObjectVariant::Null => Ok(Self::Null),
            other => Err(SourceDecodeError::InvalidEntry {
                entry: b"V",
                reason: format!(
                    "expected string, name, dictionary, array, or null field value, found {:?}",
                    other.kind()
                ),
            }
            .into()),
        }
    }
}
