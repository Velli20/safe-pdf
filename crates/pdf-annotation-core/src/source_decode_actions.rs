//! Action, destination, and file-specification decoding; nothing is executed.
use crate::action_type::ActionType;
use crate::error::SourceDecodeError;
use crate::pdf_data::{
    AnnotationAction, AnnotationDestination, DestinationTarget, ExplicitDestination,
    FileSpecification, FileSpecificationDictionary, GoToAction, GoToRemoteAction, HideAction,
    HideTarget, ImportDataAction, JavaScriptAction, LaunchAction, NamedAction, RenditionAction,
    ResetFormAction, SetOcgStateAction, SubmitFormAction, TransitionAction, UriAction,
    WidgetAdditionalActions,
};
use pdf_object_reader::pdf_name::PdfName;
use pdf_object_reader::{
    FromPdfObject, ObjectAccess, ObjectContext, ObjectReadError, ReadResult,
    object_kind::ObjectKind, object_variant::ObjectVariant,
};

/// Reads an action dictionary, such as a link's or widget's `/A` entry, together
/// with its `/Next` successors. They are flattened into one `Sequence` in execution
/// order, with each action dictionary run once, so a `/Next` link that repeats an
/// action is skipped.
impl FromPdfObject for AnnotationAction {
    fn from_pdf_object(context: ObjectContext<'_, impl ObjectAccess + ?Sized>) -> ReadResult<Self> {
        let steps: Vec<_> = context
            .linked::<ActionStep>(b"Next")?
            .into_iter()
            .map(|step| step.0)
            .collect();
        Ok(match <[_; 1]>::try_from(steps) {
            Ok([action]) => action,
            Err(steps) => Self::Sequence(steps),
        })
    }
}

/// One action dictionary, without its `/Next` successors.
struct ActionStep(AnnotationAction);

impl FromPdfObject for ActionStep {
    fn from_pdf_object(
        mut context: ObjectContext<'_, impl ObjectAccess + ?Sized>,
    ) -> ReadResult<Self> {
        let action_type = context.entries()?.required::<ActionType>(b"S")?;
        Ok(Self(match action_type {
            ActionType::GoTo => AnnotationAction::GoTo(context.decode()?),
            ActionType::GoToRemote => AnnotationAction::GoToRemote(context.decode()?),
            ActionType::Uri => AnnotationAction::Uri(context.decode()?),
            ActionType::Launch => AnnotationAction::Launch(context.decode()?),
            ActionType::Named => AnnotationAction::Named(context.decode()?),
            ActionType::SubmitForm => AnnotationAction::SubmitForm(context.decode()?),
            ActionType::ResetForm => AnnotationAction::ResetForm(context.decode()?),
            ActionType::ImportData => AnnotationAction::ImportData(context.decode()?),
            ActionType::JavaScript => AnnotationAction::JavaScript(context.decode()?),
            ActionType::SetOCGState => AnnotationAction::SetOCGState(context.decode()?),
            ActionType::Rendition => AnnotationAction::Rendition(context.decode()?),
            ActionType::Trans => AnnotationAction::Trans(context.decode()?),
            ActionType::GoTo3DView => AnnotationAction::GoTo3DView,
            ActionType::Hide => AnnotationAction::Hide(context.decode()?),
            ActionType::Unknown(name) => AnnotationAction::Unknown {
                action_type: name.to_vec(),
            },
        }))
    }
}

impl FromPdfObject for GoToAction {
    fn from_pdf_object(context: ObjectContext<'_, impl ObjectAccess + ?Sized>) -> ReadResult<Self> {
        let mut action = context.dictionary()?;
        Ok(Self {
            destination: action.required(b"D")?,
        })
    }
}

impl FromPdfObject for GoToRemoteAction {
    fn from_pdf_object(context: ObjectContext<'_, impl ObjectAccess + ?Sized>) -> ReadResult<Self> {
        let mut action = context.dictionary()?;
        Ok(Self {
            file_specification: action.required(b"F")?,
            destination: action.optional(b"D")?,
            // Advisory viewer hint, so a malformed value (e.g. the name `/false`) is
            // treated as absent rather than rejecting the annotation.
            new_window: action.lenient(b"NewWindow"),
        })
    }
}

impl FromPdfObject for UriAction {
    fn from_pdf_object(context: ObjectContext<'_, impl ObjectAccess + ?Sized>) -> ReadResult<Self> {
        let mut action = context.dictionary()?;
        Ok(Self {
            uri: action.required(b"URI")?,
            is_map: action.optional(b"IsMap")?,
        })
    }
}

impl FromPdfObject for LaunchAction {
    fn from_pdf_object(context: ObjectContext<'_, impl ObjectAccess + ?Sized>) -> ReadResult<Self> {
        let mut action = context.dictionary()?;
        Ok(Self {
            file_specification: action.optional(b"F")?,
        })
    }
}

impl FromPdfObject for NamedAction {
    fn from_pdf_object(context: ObjectContext<'_, impl ObjectAccess + ?Sized>) -> ReadResult<Self> {
        let mut action = context.dictionary()?;
        Ok(Self {
            name: action.required(b"N")?,
        })
    }
}

impl FromPdfObject for SubmitFormAction {
    fn from_pdf_object(context: ObjectContext<'_, impl ObjectAccess + ?Sized>) -> ReadResult<Self> {
        let mut action = context.dictionary()?;
        Ok(Self {
            file_specification: action.optional(b"F")?,
            fields: action.optional(b"Fields")?,
            flags: action.optional(b"Flags")?,
        })
    }
}

impl FromPdfObject for ResetFormAction {
    fn from_pdf_object(context: ObjectContext<'_, impl ObjectAccess + ?Sized>) -> ReadResult<Self> {
        let mut action = context.dictionary()?;
        Ok(Self {
            fields: action.optional(b"Fields")?,
            flags: action.optional(b"Flags")?,
        })
    }
}

impl FromPdfObject for ImportDataAction {
    fn from_pdf_object(context: ObjectContext<'_, impl ObjectAccess + ?Sized>) -> ReadResult<Self> {
        let mut action = context.dictionary()?;
        Ok(Self {
            file_specification: action.required(b"F")?,
        })
    }
}

impl FromPdfObject for JavaScriptAction {
    fn from_pdf_object(context: ObjectContext<'_, impl ObjectAccess + ?Sized>) -> ReadResult<Self> {
        let mut action = context.dictionary()?;
        Ok(Self {
            script: action.required(b"JS")?,
        })
    }
}

impl FromPdfObject for SetOcgStateAction {
    fn from_pdf_object(context: ObjectContext<'_, impl ObjectAccess + ?Sized>) -> ReadResult<Self> {
        let mut action = context.dictionary()?;
        Ok(Self {
            state: action.required(b"State")?,
            preserve_rb: action.optional(b"PreserveRB")?,
        })
    }
}

impl FromPdfObject for RenditionAction {
    fn from_pdf_object(context: ObjectContext<'_, impl ObjectAccess + ?Sized>) -> ReadResult<Self> {
        let mut action = context.dictionary()?;
        Ok(Self {
            operation: action.optional(b"OP")?,
        })
    }
}

impl FromPdfObject for TransitionAction {
    fn from_pdf_object(context: ObjectContext<'_, impl ObjectAccess + ?Sized>) -> ReadResult<Self> {
        let mut action = context.dictionary()?;
        Ok(Self {
            duration: action.optional(b"D")?,
        })
    }
}

impl FromPdfObject for HideAction {
    fn from_pdf_object(context: ObjectContext<'_, impl ObjectAccess + ?Sized>) -> ReadResult<Self> {
        let mut action = context.dictionary()?;
        Ok(Self {
            targets: action.optional_list(b"T")?,
            hide: action.optional(b"H")?.unwrap_or(true),
        })
    }
}

/// Reads one `/T` entry of a hide action: a field name, or an annotation or field
/// dictionary identified by the indirect object holding it.
impl FromPdfObject for HideTarget {
    fn from_pdf_object(context: ObjectContext<'_, impl ObjectAccess + ?Sized>) -> ReadResult<Self> {
        if !context.object().is_dictionary() {
            return Ok(Self::FieldName(context.decode()?));
        }
        Ok(match context.dictionary()?.object_number() {
            Some(number) => Self::Object { number },
            None => Self::Unresolved,
        })
    }
}

/// Reads the pointer and focus triggers of a widget's `/AA` dictionary.
impl FromPdfObject for WidgetAdditionalActions {
    fn from_pdf_object(context: ObjectContext<'_, impl ObjectAccess + ?Sized>) -> ReadResult<Self> {
        let mut actions = context.dictionary()?;
        Ok(Self {
            cursor_enter: actions.optional(b"E")?,
            cursor_exit: actions.optional(b"X")?,
            mouse_down: actions.optional(b"D")?,
            mouse_up: actions.optional(b"U")?,
            focus: actions.optional(b"Fo")?,
            blur: actions.optional(b"Bl")?,
        })
    }
}

/// Reads a named destination (a string or name) or an explicit destination array.
impl FromPdfObject for AnnotationDestination {
    fn from_pdf_object(context: ObjectContext<'_, impl ObjectAccess + ?Sized>) -> ReadResult<Self> {
        if context.object().is_array() {
            return Ok(Self::Explicit(Box::new(context.decode()?)));
        }
        Ok(Self::Named {
            name: context.decode()?,
        })
    }
}

/// Reads an explicit destination array `[page /Mode parameters...]`.
impl FromPdfObject for ExplicitDestination {
    fn from_pdf_object(context: ObjectContext<'_, impl ObjectAccess + ?Sized>) -> ReadResult<Self> {
        let mut items = context.array()?;
        let Some(page) = items.array().first() else {
            return Err(ObjectReadError::ArrayIndexOutOfBounds {
                index: 0,
                length: 0,
            });
        };
        let page = match items.is_absent(page)? {
            true => DestinationTarget::Null,
            false => DestinationTarget::try_from(page)?,
        };
        let mode = items.at::<PdfName>(1)?;
        Ok(match mode.as_ref() {
            b"XYZ" => Self::Xyz {
                page,
                left: items.optional_at(2)?,
                top: items.optional_at(3)?,
                zoom: items.optional_at(4)?,
            },
            b"Fit" => Self::Fit { page },
            b"FitH" => Self::FitH {
                page,
                top: items.optional_at(2)?,
            },
            b"FitV" => Self::FitV {
                page,
                left: items.optional_at(2)?,
            },
            b"FitR" => Self::FitR {
                page,
                left: items.at(2)?,
                bottom: items.at(3)?,
                right: items.at(4)?,
                top: items.at(5)?,
            },
            b"FitB" => Self::FitB { page },
            b"FitBH" => Self::FitBH {
                page,
                top: items.optional_at(2)?,
            },
            b"FitBV" => Self::FitBV {
                page,
                left: items.optional_at(2)?,
            },
            other => {
                return Err(SourceDecodeError::InvalidEntry {
                    entry: b"D",
                    reason: format!("unsupported destination type '{other:?}'"),
                }
                .into());
            }
        })
    }
}

/// Reads the page target of an explicit destination from its unresolved element.
///
/// A page reference keeps its identity, so the element is inspected as written rather
/// than decoded; a target that resolves to null is checked by the caller.
impl TryFrom<&ObjectVariant> for DestinationTarget {
    type Error = ObjectReadError;

    fn try_from(value: &ObjectVariant) -> ReadResult<Self> {
        Ok(match value {
            ObjectVariant::Reference(id) => Self::Reference {
                number: id.number(),
                generation: id.generation(),
            },
            ObjectVariant::Integer(index) => Self::PageIndex {
                index: u32::try_from(*index).map_err(|_| SourceDecodeError::ResourceLimit)?,
            },
            ObjectVariant::Dictionary(_) => Self::Dictionary,
            other => {
                return Err(ObjectReadError::TypeMismatch {
                    expected: ObjectKind::Dictionary,
                    actual: other.kind(),
                });
            }
        })
    }
}

/// Reads a file specification dictionary, or a string naming the file path.
impl FromPdfObject for FileSpecification {
    fn from_pdf_object(context: ObjectContext<'_, impl ObjectAccess + ?Sized>) -> ReadResult<Self> {
        if !context.object().is_dictionary() {
            return Ok(Self::Path(context.decode()?));
        }
        let mut dictionary = context.dictionary()?;
        Ok(Self::Dictionary(Box::new(FileSpecificationDictionary {
            file_system: dictionary.optional(b"FS")?,
            file_name: dictionary.optional(b"F")?,
            unicode_file_name: dictionary.optional(b"UF")?,
            mac_file_name: dictionary.optional(b"Mac")?,
            dos_file_name: dictionary.optional(b"DOS")?,
            unix_file_name: dictionary.optional(b"Unix")?,
            volatile: dictionary.optional(b"V")?,
        })))
    }
}
