//! Encoding of values as PDF objects: the counterpart of `pdf-object-reader`.
//!
//! - [`ToPdfObject`] converts a value into an
//!   [`ObjectVariant`](pdf_object_reader::object_variant::ObjectVariant), as
//!   [`FromPdfObject`](pdf_object_reader::FromPdfObject) converts it back. The crate that owns a
//!   type implements it.
//! - [`ToPdfEntries`] adds a value to the dictionary of another, for one that is only some of its
//!   entries.
//! - [`ObjectStore`] numbers and holds the indirect objects of a document being written.
//! - [`ObjectRef`] is a reference to one of them, typed by what it holds. Reserving an object
//!   before filling it lets objects refer to each other.
//! - [`DictionaryEncoder`] builds dictionaries and streams from typed values.
//! - [`ObjectSerializer`] writes objects in PDF syntax.
//! - [`PdfVersion`] is the version of PDF the objects are written for.
//!
//! Assembling a file from the objects is the work of `pdf-writer`.
#![deny(missing_docs)]
#![warn(unreachable_pub)]

mod dictionary_encoder;
mod error;
mod object_numbers;
mod object_ref;
mod object_serializer;
mod object_store;
mod pdf_version;
mod to_pdf_entries;
mod to_pdf_object;

pub use dictionary_encoder::DictionaryEncoder;
pub use error::{ObjectWriteError, ObjectWriteResult};
pub use object_numbers::ObjectNumbers;
pub use object_ref::ObjectRef;
pub use object_serializer::ObjectSerializer;
pub use object_store::ObjectStore;
pub use pdf_version::PdfVersion;
pub use to_pdf_entries::ToPdfEntries;
pub use to_pdf_object::{ByteString, TextString, ToPdfObject};
