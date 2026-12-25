//! Actions of links, buttons and bookmarks.

use pdf_annotation_core::pdf_data::{
    AnnotationAction, FileSpecification, FileSpecificationDictionary, HideTarget,
    WidgetAdditionalActions,
};
use pdf_object_reader::{object_id::ObjectId, object_variant::ObjectVariant};
use pdf_optional_content::{OcgOperation, OcgState, OcgTarget};

use crate::{
    dictionary_encoder::DictionaryEncoder,
    error::{WriteError, WriteResult},
    object_store::ObjectStore,
    to_pdf_object::{ByteString, ToPdfObject},
};

/// A sequence is written as its first action, with the others to follow it.
impl ToPdfObject for AnnotationAction {
    fn to_pdf_object(&self, objects: &mut ObjectStore) -> WriteResult<ObjectVariant> {
        let mut steps = self.steps().iter().map(ActionStep);
        let Some(first) = steps.next() else {
            return Err(WriteError::IncompleteAction("an empty sequence of actions"));
        };
        let mut dictionary = DictionaryEncoder::new(objects);
        first.describe(&mut dictionary)?;
        let following: Vec<_> = steps.collect();
        if !following.is_empty() {
            dictionary.entry(b"Next", following.as_slice())?;
        }
        Ok(dictionary.finish())
    }
}

/// One action, without those that follow it.
struct ActionStep<'a>(&'a AnnotationAction);

impl ToPdfObject for ActionStep<'_> {
    fn to_pdf_object(&self, objects: &mut ObjectStore) -> WriteResult<ObjectVariant> {
        let mut dictionary = DictionaryEncoder::new(objects);
        self.describe(&mut dictionary)?;
        Ok(dictionary.finish())
    }
}

impl ActionStep<'_> {
    /// Adds the entries of the action to `dictionary`.
    fn describe(&self, dictionary: &mut DictionaryEncoder<'_>) -> WriteResult<()> {
        match self.0 {
            AnnotationAction::GoTo { destination } => {
                dictionary.name(b"S", b"GoTo");
                dictionary.entry(b"D", destination)
            }
            AnnotationAction::GoToRemote {
                file_specification,
                destination,
                new_window,
            } => {
                dictionary.name(b"S", b"GoToR");
                dictionary.entry(b"F", file_specification)?;
                dictionary.optional(b"D", destination.as_ref())?;
                dictionary.optional(b"NewWindow", new_window.as_ref())
            }
            AnnotationAction::Uri { uri, is_map } => {
                dictionary.name(b"S", b"URI");
                dictionary.entry(b"URI", &ByteString(uri))?;
                dictionary.optional(b"IsMap", is_map.as_ref())
            }
            AnnotationAction::Launch { file_specification } => {
                dictionary.name(b"S", b"Launch");
                dictionary.optional(b"F", file_specification.as_ref())
            }
            AnnotationAction::Named { name } => {
                dictionary.name(b"S", b"Named");
                dictionary.name(b"N", name);
                Ok(())
            }
            AnnotationAction::SubmitForm {
                file_specification,
                fields,
                flags,
            } => {
                dictionary.name(b"S", b"SubmitForm");
                dictionary.optional(b"F", file_specification.as_ref())?;
                dictionary.optional(b"Fields", fields.as_deref().map(FieldNames).as_ref())?;
                dictionary.optional(b"Flags", flags.map(i64::from).as_ref())
            }
            AnnotationAction::ResetForm { fields, flags } => {
                dictionary.name(b"S", b"ResetForm");
                dictionary.optional(b"Fields", fields.as_deref().map(FieldNames).as_ref())?;
                dictionary.optional(b"Flags", flags.map(i64::from).as_ref())
            }
            AnnotationAction::ImportData { file_specification } => {
                dictionary.name(b"S", b"ImportData");
                dictionary.entry(b"F", file_specification)
            }
            AnnotationAction::JavaScript { script } => {
                dictionary.name(b"S", b"JavaScript");
                dictionary.entry(b"JS", &ByteString(script))
            }
            AnnotationAction::SetOCGState { state, preserve_rb } => {
                dictionary.name(b"S", b"SetOCGState");
                dictionary.entry(b"State", state)?;
                dictionary.optional(b"PreserveRB", preserve_rb.as_ref())
            }
            AnnotationAction::Hide { targets, hide } => {
                dictionary.name(b"S", b"Hide");
                dictionary.entry(b"T", targets.as_slice())?;
                dictionary.entry(b"H", hide)
            }
            AnnotationAction::Rendition { .. } => {
                Err(WriteError::IncompleteAction("a rendition action"))
            }
            AnnotationAction::Trans { .. } => {
                Err(WriteError::IncompleteAction("a transition action"))
            }
            AnnotationAction::GoTo3DView => Err(WriteError::IncompleteAction("a 3D view action")),
            AnnotationAction::Sequence(_) => {
                Err(WriteError::IncompleteAction("a nested sequence of actions"))
            }
            AnnotationAction::Unknown { .. } => {
                Err(WriteError::IncompleteAction("an action of unknown type"))
            }
        }
    }
}

/// The fully qualified names of the fields an action applies to.
struct FieldNames<'a, T>(&'a [T]);

impl<T: AsRef<[u8]>> ToPdfObject for FieldNames<'_, T> {
    fn to_pdf_object(&self, objects: &mut ObjectStore) -> WriteResult<ObjectVariant> {
        let names: Vec<_> = self
            .0
            .iter()
            .map(|name| ByteString(name.as_ref()))
            .collect();
        names.as_slice().to_pdf_object(objects)
    }
}

impl ToPdfObject for HideTarget {
    fn to_pdf_object(&self, objects: &mut ObjectStore) -> WriteResult<ObjectVariant> {
        match self {
            Self::FieldName(name) => ByteString(name).to_pdf_object(objects),
            Self::Object { number } => Ok(ObjectVariant::Reference(ObjectId::new(*number, 0))),
            Self::Unresolved => Err(WriteError::IncompleteAction(
                "a hide action on an unidentified annotation",
            )),
        }
    }
}

/// Each operation is followed by the groups it applies to.
impl ToPdfObject for OcgState {
    fn to_pdf_object(&self, _objects: &mut ObjectStore) -> WriteResult<ObjectVariant> {
        let mut array = Vec::new();
        for change in &self.changes {
            array.push(ObjectVariant::name_from_bytes(match change.operation {
                OcgOperation::On => b"ON",
                OcgOperation::Off => b"OFF",
                OcgOperation::Toggle => b"Toggle",
            }));
            for group in &change.groups {
                let OcgTarget::Reference { number, generation } = group else {
                    return Err(WriteError::IncompleteAction(
                        "an action on an unidentified layer",
                    ));
                };
                array.push(ObjectVariant::Reference(ObjectId::new(
                    *number,
                    *generation,
                )));
            }
        }
        Ok(ObjectVariant::Array(array.into()))
    }
}

impl ToPdfObject for WidgetAdditionalActions {
    fn to_pdf_object(&self, objects: &mut ObjectStore) -> WriteResult<ObjectVariant> {
        let mut dictionary = DictionaryEncoder::new(objects);
        dictionary.optional(b"E", self.cursor_enter.as_ref())?;
        dictionary.optional(b"X", self.cursor_exit.as_ref())?;
        dictionary.optional(b"D", self.mouse_down.as_ref())?;
        dictionary.optional(b"U", self.mouse_up.as_ref())?;
        dictionary.optional(b"Fo", self.focus.as_ref())?;
        dictionary.optional(b"Bl", self.blur.as_ref())?;
        Ok(dictionary.finish())
    }
}

impl ToPdfObject for FileSpecification {
    fn to_pdf_object(&self, objects: &mut ObjectStore) -> WriteResult<ObjectVariant> {
        match self {
            Self::Dictionary(specification) => specification.to_pdf_object(objects),
            Self::Path(path) => ByteString(path).to_pdf_object(objects),
        }
    }
}

impl ToPdfObject for FileSpecificationDictionary {
    fn to_pdf_object(&self, objects: &mut ObjectStore) -> WriteResult<ObjectVariant> {
        let mut dictionary = DictionaryEncoder::new(objects);
        dictionary.name(b"Type", b"Filespec");
        dictionary.optional_name(b"FS", self.file_system.as_deref());
        dictionary.optional_bytes(b"F", self.file_name.as_deref())?;
        dictionary.optional_bytes(b"UF", self.unicode_file_name.as_deref())?;
        dictionary.optional_bytes(b"Mac", self.mac_file_name.as_deref())?;
        dictionary.optional_bytes(b"DOS", self.dos_file_name.as_deref())?;
        dictionary.optional_bytes(b"Unix", self.unix_file_name.as_deref())?;
        dictionary.optional(b"V", self.volatile.as_ref())?;
        Ok(dictionary.finish())
    }
}
