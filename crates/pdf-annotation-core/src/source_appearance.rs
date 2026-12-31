//! Appearance dictionaries: how they are read and written, and the streams they hold.
use crate::pdf_data::{AppearanceDictionary, AppearanceState, AppearanceStreams, SourceAnnotation};
use pdf_object_reader::{
    FromPdfObject, LazyHandle, ObjectAccess, ObjectContext, ObjectReadError, ReadResult,
    object_kind::ObjectKind, object_variant::ObjectVariant, pdf_name::PdfName,
};
use pdf_object_writer::{DictionaryEncoder, ObjectStore, ObjectWriteResult, ToPdfObject};
use pdf_resources::form::FormXObject;

impl SourceAnnotation {
    /// The normal appearance, if there is one.
    pub fn normal_streams(&self) -> Option<&AppearanceStreams> {
        self.appearance.as_ref()?.normal.as_ref()
    }
}

impl<S> AppearanceStreams<S> {
    /// The stream drawn for `state`: the single stream whatever the state, or the
    /// stream named `state`.
    pub fn stream(&self, state: Option<&[u8]>) -> Option<&S> {
        match self {
            Self::Stream(stream) => Some(stream),
            Self::States(states) => {
                let state = state?;
                states
                    .iter()
                    .find(|candidate| *candidate.name == *state)
                    .map(|candidate| &candidate.stream)
            }
        }
    }

    /// The named states; none for a single stream.
    pub fn states(&self) -> &[AppearanceState<S>] {
        match self {
            Self::Stream(_) => &[],
            Self::States(states) => states,
        }
    }

    /// Whether there is a stream for the state `name` in particular.
    pub fn has_state(&self, name: &[u8]) -> bool {
        self.states().iter().any(|state| *state.name == *name)
    }

    /// Every stream, whatever its state.
    pub fn streams(&self) -> impl Iterator<Item = &S> {
        let single = match self {
            Self::Stream(stream) => Some(stream),
            Self::States(_) => None,
        };
        let by_state = self.states().iter().map(|state| &state.stream);
        single.into_iter().chain(by_state)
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

impl<S: ToPdfObject> ToPdfObject for AppearanceDictionary<S> {
    fn to_pdf_object(&self, objects: &mut ObjectStore) -> ObjectWriteResult<ObjectVariant> {
        let mut dictionary = DictionaryEncoder::new(objects);
        dictionary.optional(b"N", self.normal.as_ref())?;
        dictionary.optional(b"D", self.down.as_ref())?;
        Ok(dictionary.finish())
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

impl<S: ToPdfObject> ToPdfObject for AppearanceStreams<S> {
    fn to_pdf_object(&self, objects: &mut ObjectStore) -> ObjectWriteResult<ObjectVariant> {
        match self {
            Self::Stream(stream) => stream.to_pdf_object(objects),
            Self::States(states) => {
                let mut dictionary = DictionaryEncoder::new(objects);
                for state in states {
                    dictionary.entry(state.name.as_bytes(), &state.stream)?;
                }
                Ok(dictionary.finish())
            }
        }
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
