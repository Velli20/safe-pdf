//! PDF writing engine for serializing PDF objects, cross-reference sections,
//! content streams, images, and complete or incremental PDF documents.

pub mod content_writer;
pub mod counting_writer;
pub mod document_builder;
pub mod document_writer;
pub mod error;
pub mod image_encoder;
pub mod object_serializer;
pub mod page_copier;
pub mod xref_writer;

pub use content_writer::{ContentBuilder, write_operator, write_operators};
pub use counting_writer::CountingWriter;
pub use document_builder::{DocumentBuilder, DocumentInfo, FontId, ImageId, PageBuilder, PageSize};
pub use document_writer::{PdfWriter, WriterOptions};
pub use error::WriteError;
pub use image_encoder::{EncodedImage, JpegColorSpace};
pub use object_serializer::{
    StreamEncodeOptions, write_array, write_dictionary, write_hex_string, write_indirect_object,
    write_integer, write_literal_string, write_name, write_object, write_real, write_reference,
    write_stream_object, write_string,
};
pub use page_copier::{ObjectCopier, copy_page, extract_pages, merge_documents};
pub use xref_writer::{XrefEntry, XrefMode, write_xref_stream, write_xref_table};
