//! The values of form fields on their own, apart from the document they belong to.
//!
//! [`FormData`] is taken from the fields of a document and filled into them, and is read from
//! and written to FDF and XFDF files. Such files can come from anywhere: they are read within
//! [limits](FormDataError::TooLarge), nothing they refer to is opened, XML that declares a
//! document type is refused, and scripts, annotations and pages in them are passed over.

#![deny(missing_docs)]
#![warn(unreachable_pub)]

mod data_collector;
mod error;
mod fdf_field;
mod fdf_file;
mod fdf_reader;
mod fdf_writer;
mod field_name_tree;
mod form_data;
mod form_export;
mod form_fill;
mod xfdf_reader;
mod xfdf_writer;
mod xml_attributes;
mod xml_reader;
mod xml_text;

pub use error::{FormDataError, FormDataResult};
pub use form_data::{FormData, FormDataField, FormDataFormat, FormDataValue};
pub use form_fill::{FormFillReport, RejectedValue, RejectionReason};
