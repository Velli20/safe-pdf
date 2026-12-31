//! The types of actions and the names files give them.

use pdf_object_reader::{
    FromPdfObject, ObjectAccess, ObjectContext, ReadResult, pdf_name::PdfName,
};

/// What an action does, as its `/S` entry names it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ActionType {
    /// Goes to a destination in the document.
    GoTo,
    /// Goes to a destination in another document.
    GoToRemote,
    /// Resolves a URI.
    Uri,
    /// Launches an application or opens a file.
    Launch,
    /// Runs an action the viewer predefines.
    Named,
    /// Sends form fields to a URL.
    SubmitForm,
    /// Sets form fields to their defaults.
    ResetForm,
    /// Imports field values from a file.
    ImportData,
    /// Runs a script.
    JavaScript,
    /// Sets the states of optional content groups.
    SetOCGState,
    /// Controls the playing of multimedia content.
    Rendition,
    /// Updates the display with a transition.
    Trans,
    /// Sets the view of a 3D annotation.
    GoTo3DView,
    /// Hides or shows annotations.
    Hide,
    /// A vendor or future type.
    Unknown(PdfName),
}

impl ActionType {
    /// The name of the type in a file.
    pub fn name(&self) -> &[u8] {
        match self {
            Self::GoTo => b"GoTo",
            Self::GoToRemote => b"GoToR",
            Self::Uri => b"URI",
            Self::Launch => b"Launch",
            Self::Named => b"Named",
            Self::SubmitForm => b"SubmitForm",
            Self::ResetForm => b"ResetForm",
            Self::ImportData => b"ImportData",
            Self::JavaScript => b"JavaScript",
            Self::SetOCGState => b"SetOCGState",
            Self::Rendition => b"Rendition",
            Self::Trans => b"Trans",
            Self::GoTo3DView => b"GoTo3DView",
            Self::Hide => b"Hide",
            Self::Unknown(name) => name.as_bytes(),
        }
    }
}

/// Reads an action's `/S` name, preserving unknown names.
impl FromPdfObject for ActionType {
    fn from_pdf_object(context: ObjectContext<'_, impl ObjectAccess + ?Sized>) -> ReadResult<Self> {
        let name = context.decode::<PdfName>()?;
        Ok(match name.as_bytes() {
            b"GoTo" => Self::GoTo,
            b"GoToR" => Self::GoToRemote,
            b"URI" => Self::Uri,
            b"Launch" => Self::Launch,
            b"Named" => Self::Named,
            b"SubmitForm" => Self::SubmitForm,
            b"ResetForm" => Self::ResetForm,
            b"ImportData" => Self::ImportData,
            b"JavaScript" => Self::JavaScript,
            b"SetOCGState" => Self::SetOCGState,
            b"Rendition" => Self::Rendition,
            b"Trans" => Self::Trans,
            b"GoTo3DView" => Self::GoTo3DView,
            b"Hide" => Self::Hide,
            _ => Self::Unknown(name),
        })
    }
}
