//! Low-level PDF writing engine for serializing PDF objects, cross-reference sections,
//! and complete or incremental PDF documents.

pub mod counting_writer;
pub mod document_writer;
pub mod error;
pub mod object_serializer;
pub mod page_copier;
pub mod xref_writer;

pub use counting_writer::CountingWriter;
pub use document_writer::{PdfWriter, WriterOptions};
pub use error::WriteError;
pub use object_serializer::{
    StreamEncodeOptions, write_array, write_dictionary, write_hex_string, write_indirect_object,
    write_integer, write_literal_string, write_name, write_object, write_real, write_reference,
    write_stream_object, write_string,
};
pub use page_copier::{ObjectCopier, copy_page, extract_pages, merge_documents};
pub use xref_writer::{XrefEntry, XrefMode, write_xref_stream, write_xref_table};
