//! Encoding of the actions of links, buttons and bookmarks.

use pdf_object_reader::{object_id::ObjectId, object_variant::ObjectVariant};
use pdf_object_writer::{
    ByteString, DictionaryEncoder, ObjectStore, ObjectWriteResult, ToPdfObject,
};

use crate::{
    action_type::ActionType,
    encode_error::AnnotationEncodeError,
    pdf_data::{
        AnnotationAction, FileSpecification, FileSpecificationDictionary, GoToAction,
        GoToRemoteAction, HideAction, HideTarget, ImportDataAction, JavaScriptAction, LaunchAction,
        NamedAction, ResetFormAction, SetOcgStateAction, SubmitFormAction, UriAction,
        WidgetAdditionalActions,
    },
};

impl ToPdfObject for AnnotationAction {
    fn to_pdf_object(&self, objects: &mut ObjectStore) -> ObjectWriteResult<ObjectVariant> {
        let mut dictionary = DictionaryEncoder::new(objects);
        self.describe(&mut dictionary)?;
        Ok(dictionary.finish())
    }
}

impl AnnotationAction {
    /// Adds the entries of the action. A sequence is written as its first action, with the
    /// others to follow it.
    fn describe(&self, dictionary: &mut DictionaryEncoder<'_>) -> ObjectWriteResult<()> {
        match self {
            Self::GoTo(action) => action.describe(dictionary),
            Self::GoToRemote(action) => action.describe(dictionary),
            Self::Uri(action) => action.describe(dictionary),
            Self::Launch(action) => action.describe(dictionary),
            Self::Named(action) => action.describe(dictionary),
            Self::SubmitForm(action) => action.describe(dictionary),
            Self::ResetForm(action) => action.describe(dictionary),
            Self::ImportData(action) => action.describe(dictionary),
            Self::JavaScript(action) => action.describe(dictionary),
            Self::SetOCGState(action) => action.describe(dictionary),
            Self::Hide(action) => action.describe(dictionary),
            Self::Sequence(actions) => ActionSequence(actions).describe(dictionary),
            Self::Rendition(_) => {
                Err(AnnotationEncodeError::IncompleteAction("a rendition action").into())
            }
            Self::Trans(_) => {
                Err(AnnotationEncodeError::IncompleteAction("a transition action").into())
            }
            Self::GoTo3DView => {
                Err(AnnotationEncodeError::IncompleteAction("a 3D view action").into())
            }
            Self::Unknown { .. } => {
                Err(AnnotationEncodeError::IncompleteAction("an action of unknown type").into())
            }
        }
    }
}

/// Actions that run one after another.
struct ActionSequence<'a>(&'a [AnnotationAction]);

impl ActionSequence<'_> {
    /// Adds the entries of the first action, with the others to follow it.
    fn describe(&self, dictionary: &mut DictionaryEncoder<'_>) -> ObjectWriteResult<()> {
        if self
            .0
            .iter()
            .any(|action| matches!(action, AnnotationAction::Sequence(_)))
        {
            return Err(
                AnnotationEncodeError::IncompleteAction("a nested sequence of actions").into(),
            );
        }
        let Some((first, following)) = self.0.split_first() else {
            return Err(
                AnnotationEncodeError::IncompleteAction("an empty sequence of actions").into(),
            );
        };
        first.describe(dictionary)?;
        if following.is_empty() {
            return Ok(());
        }
        dictionary.entry(b"Next", following)
    }
}

impl GoToAction {
    /// Adds the entries of the action.
    fn describe(&self, dictionary: &mut DictionaryEncoder<'_>) -> ObjectWriteResult<()> {
        dictionary.name(b"S", ActionType::GoTo.name());
        dictionary.entry(b"D", &self.destination)
    }
}

impl GoToRemoteAction {
    /// Adds the entries of the action.
    fn describe(&self, dictionary: &mut DictionaryEncoder<'_>) -> ObjectWriteResult<()> {
        dictionary.name(b"S", ActionType::GoToRemote.name());
        dictionary.entry(b"F", &self.file_specification)?;
        dictionary.optional(b"D", self.destination.as_ref())?;
        dictionary.optional(b"NewWindow", self.new_window)
    }
}

impl UriAction {
    /// Adds the entries of the action.
    fn describe(&self, dictionary: &mut DictionaryEncoder<'_>) -> ObjectWriteResult<()> {
        dictionary.name(b"S", ActionType::Uri.name());
        dictionary.entry(b"URI", &ByteString(&self.uri))?;
        dictionary.optional(b"IsMap", self.is_map)
    }
}

impl LaunchAction {
    /// Adds the entries of the action.
    fn describe(&self, dictionary: &mut DictionaryEncoder<'_>) -> ObjectWriteResult<()> {
        dictionary.name(b"S", ActionType::Launch.name());
        dictionary.optional(b"F", self.file_specification.as_ref())
    }
}

impl NamedAction {
    /// Adds the entries of the action.
    fn describe(&self, dictionary: &mut DictionaryEncoder<'_>) -> ObjectWriteResult<()> {
        dictionary.name(b"S", ActionType::Named.name());
        dictionary.name(b"N", &self.name);
        Ok(())
    }
}

impl SubmitFormAction {
    /// Adds the entries of the action.
    fn describe(&self, dictionary: &mut DictionaryEncoder<'_>) -> ObjectWriteResult<()> {
        dictionary.name(b"S", ActionType::SubmitForm.name());
        dictionary.optional(b"F", self.file_specification.as_ref())?;
        dictionary.optional(b"Fields", self.fields.as_deref().map(FieldNames))?;
        dictionary.optional(b"Flags", self.flags.map(i64::from))
    }
}

impl ResetFormAction {
    /// Adds the entries of the action.
    fn describe(&self, dictionary: &mut DictionaryEncoder<'_>) -> ObjectWriteResult<()> {
        dictionary.name(b"S", ActionType::ResetForm.name());
        dictionary.optional(b"Fields", self.fields.as_deref().map(FieldNames))?;
        dictionary.optional(b"Flags", self.flags.map(i64::from))
    }
}

impl ImportDataAction {
    /// Adds the entries of the action.
    fn describe(&self, dictionary: &mut DictionaryEncoder<'_>) -> ObjectWriteResult<()> {
        dictionary.name(b"S", ActionType::ImportData.name());
        dictionary.entry(b"F", &self.file_specification)
    }
}

impl JavaScriptAction {
    /// Adds the entries of the action.
    fn describe(&self, dictionary: &mut DictionaryEncoder<'_>) -> ObjectWriteResult<()> {
        dictionary.name(b"S", ActionType::JavaScript.name());
        dictionary.entry(b"JS", &ByteString(&self.script))
    }
}

impl SetOcgStateAction {
    /// Adds the entries of the action.
    fn describe(&self, dictionary: &mut DictionaryEncoder<'_>) -> ObjectWriteResult<()> {
        dictionary.name(b"S", ActionType::SetOCGState.name());
        dictionary.entry(b"State", &self.state)?;
        dictionary.optional(b"PreserveRB", self.preserve_rb)
    }
}

impl HideAction {
    /// Adds the entries of the action.
    fn describe(&self, dictionary: &mut DictionaryEncoder<'_>) -> ObjectWriteResult<()> {
        dictionary.name(b"S", ActionType::Hide.name());
        dictionary.entry(b"T", self.targets.as_slice())?;
        dictionary.entry(b"H", &self.hide)
    }
}

/// The fully qualified names of the fields an action applies to.
struct FieldNames<'a, T>(&'a [T]);

impl<T: AsRef<[u8]>> ToPdfObject for FieldNames<'_, T> {
    fn to_pdf_object(&self, objects: &mut ObjectStore) -> ObjectWriteResult<ObjectVariant> {
        let names: Vec<_> = self
            .0
            .iter()
            .map(|name| ByteString(name.as_ref()))
            .collect();
        names.as_slice().to_pdf_object(objects)
    }
}

impl ToPdfObject for HideTarget {
    fn to_pdf_object(&self, objects: &mut ObjectStore) -> ObjectWriteResult<ObjectVariant> {
        match self {
            Self::FieldName(name) => ByteString(name).to_pdf_object(objects),
            Self::Object { number } => Ok(ObjectVariant::Reference(ObjectId::new(*number, 0))),
            Self::Unresolved => Err(AnnotationEncodeError::IncompleteAction(
                "a hide action on an unidentified annotation",
            )
            .into()),
        }
    }
}

impl ToPdfObject for WidgetAdditionalActions {
    fn to_pdf_object(&self, objects: &mut ObjectStore) -> ObjectWriteResult<ObjectVariant> {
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
    fn to_pdf_object(&self, objects: &mut ObjectStore) -> ObjectWriteResult<ObjectVariant> {
        match self {
            Self::Dictionary(specification) => specification.to_pdf_object(objects),
            Self::Path(path) => ByteString(path).to_pdf_object(objects),
        }
    }
}

impl ToPdfObject for FileSpecificationDictionary {
    fn to_pdf_object(&self, objects: &mut ObjectStore) -> ObjectWriteResult<ObjectVariant> {
        let mut dictionary = DictionaryEncoder::new(objects);
        dictionary.name(b"Type", b"Filespec");
        dictionary.optional_name(b"FS", self.file_system.as_deref());
        dictionary.optional(b"F", self.file_name.as_deref().map(ByteString))?;
        dictionary.optional(b"UF", self.unicode_file_name.as_deref().map(ByteString))?;
        dictionary.optional(b"Mac", self.mac_file_name.as_deref().map(ByteString))?;
        dictionary.optional(b"DOS", self.dos_file_name.as_deref().map(ByteString))?;
        dictionary.optional(b"Unix", self.unix_file_name.as_deref().map(ByteString))?;
        dictionary.optional(b"V", self.volatile)?;
        Ok(dictionary.finish())
    }
}
