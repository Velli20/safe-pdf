//! Reading and writing of the cross-reference sections of PDF files.
//!
//! [`xref_builder::XrefBuilder`] locates the `startxref` markers of a complete input,
//! parses the traditional tables and cross-reference streams they name, and merges the
//! `/Prev` and `/XRefStm` revision chains into one table. Damaged tables are repaired by
//! the private recovery modules, and a file whose markers lead nowhere is reindexed by a
//! linear scan of its objects. The result is a
//! [`CrossReferenceTable`](cross_reference_table::CrossReferenceTable) with its
//! [`Trailer`](trailer::Trailer).
//!
//! [`xref_writer::XrefWriter`] collects where the objects of a new revision were written, and
//! writes the table or stream that locates them.

pub mod cross_reference_table;
pub mod error;
mod linear_object_scanner;
pub mod trailer;
pub mod xref_builder;
mod xref_objects;
mod xref_recovery;
mod xref_stream;
mod xref_table_parser;
pub mod xref_writer;
