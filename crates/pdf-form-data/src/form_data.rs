//! The values of the fields of a form.

use crate::{
    error::{FormDataError, FormDataResult},
    fdf_file::FDF_HEADER,
};

/// How far into a file the header can be.
const HEADER_SEARCH_LENGTH: usize = 1024;

/// The values of form fields, by the full names of the fields.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FormData {
    /// The fields.
    pub fields: Vec<FormDataField>,
}

/// The value of a form field.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FormDataField {
    /// The full name, whose parts are separated by periods.
    pub name: String,
    /// The value.
    pub value: FormDataValue,
}

/// What a field can have as its value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FormDataValue {
    /// The state of checkboxes or radio buttons, which is `Off` when none is on. XFDF does not
    /// tell it from text.
    State(String),
    /// Text, or the chosen option of a list. It is empty without a value.
    Text(String),
    /// The chosen options of a list with several.
    List(Vec<String>),
}

impl FormDataValue {
    /// The texts of the value.
    #[must_use]
    pub fn texts(&self) -> &[String] {
        match self {
            Self::State(text) | Self::Text(text) => std::slice::from_ref(text),
            Self::List(texts) => texts,
        }
    }
}

/// A format of files with form data.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FormDataFormat {
    /// The Forms Data Format, in the syntax of PDF.
    Fdf,
    /// The XML Forms Data Format.
    Xfdf,
}

impl FormData {
    /// Reads an FDF or XFDF file, whichever `file` is.
    ///
    /// # Errors
    /// Fails when it is neither, is damaged, or exceeds the limits.
    pub fn read(file: &[u8]) -> FormDataResult<Self> {
        if file.starts_with(FDF_HEADER) {
            return Self::from_fdf(file);
        }
        let text = file.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(file);
        if text.trim_ascii_start().starts_with(b"<") {
            return Self::from_xfdf(file);
        }
        // Some programs put something else before the header.
        let start = file.get(..HEADER_SEARCH_LENGTH.min(file.len()));
        let mut start = start.unwrap_or_default().windows(FDF_HEADER.len());
        if start.any(|start| start == FDF_HEADER) {
            return Self::from_fdf(file);
        }
        Err(FormDataError::UnknownFormat)
    }

    /// Writes the data as a file in `format`.
    ///
    /// # Errors
    /// Fails when a name has too many parts, or a text cannot be represented.
    pub fn write(&self, format: FormDataFormat) -> FormDataResult<Vec<u8>> {
        match format {
            FormDataFormat::Fdf => self.to_fdf(),
            FormDataFormat::Xfdf => Ok(self.to_xfdf()?.into_bytes()),
        }
    }
}
