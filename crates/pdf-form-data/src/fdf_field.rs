//! The fields in an FDF file.

use pdf_annotation_core::field_scripts::ScriptText;
use pdf_object_reader::{
    FromPdfObject, ObjectAccess, ObjectContext, ReadResult, object_variant::ObjectVariant,
    pdf_array::PdfArray, text_string,
};

use crate::form_data::FormDataValue;

/// The dictionary with the form data.
#[derive(Default)]
pub(crate) struct FdfDictionary {
    /// The fields and groups that are in no group.
    pub(crate) fields: PdfArray,
}

impl FromPdfObject for FdfDictionary {
    fn from_pdf_object(context: ObjectContext<'_, impl ObjectAccess + ?Sized>) -> ReadResult<Self> {
        let mut entries = context.dictionary()?;
        Ok(Self {
            fields: entries.optional(b"Fields")?.unwrap_or_default(),
        })
    }
}

/// The catalog of an FDF file.
pub(crate) struct FdfCatalog {
    /// The form data.
    pub(crate) data: FdfDictionary,
}

impl FromPdfObject for FdfCatalog {
    fn from_pdf_object(context: ObjectContext<'_, impl ObjectAccess + ?Sized>) -> ReadResult<Self> {
        Ok(Self {
            data: context.dictionary()?.required(b"FDF")?,
        })
    }
}

/// A field or group. What cannot be read of it is left out.
pub(crate) struct FdfField {
    /// The part of the name that the groups above do not state.
    pub(crate) name: String,
    /// The value, if it has one.
    pub(crate) value: Option<FormDataValue>,
    /// The fields and groups below.
    pub(crate) kids: Vec<ObjectVariant>,
}

impl FromPdfObject for FdfField {
    fn from_pdf_object(context: ObjectContext<'_, impl ObjectAccess + ?Sized>) -> ReadResult<Self> {
        let mut entries = context.dictionary()?;
        let kids: Option<PdfArray> = entries.lenient(b"Kids");
        Ok(Self {
            name: entries.lenient(b"T").unwrap_or_default(),
            value: entries.lenient(b"V"),
            kids: kids.unwrap_or_default().into_iter().collect(),
        })
    }
}

impl FromPdfObject for FormDataValue {
    fn from_pdf_object(
        mut context: ObjectContext<'_, impl ObjectAccess + ?Sized>,
    ) -> ReadResult<Self> {
        if context.object().is_name() {
            return Ok(Self::State(context.decode()?));
        }
        if let Ok(mut texts) = context.reborrow().array() {
            return Ok(Self::List(texts.read_all()?));
        }
        // Long texts can be in streams.
        let ScriptText(text) = context.decode()?;
        Ok(Self::Text(text_string::decode(&text)?))
    }
}
