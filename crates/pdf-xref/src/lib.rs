//! Cross-reference discovery for PDF files.
//!
//! [`xref_builder::XrefBuilder`] locates the `startxref` markers of a complete input,
//! parses the traditional tables and cross-reference streams they name, and merges the
//! `/Prev` and `/XRefStm` revision chains into one table. Damaged tables are repaired by
//! the private recovery modules, and a file whose markers lead nowhere is reindexed by a
//! linear scan of its objects.

pub mod error;
mod linear_object_scanner;
pub mod xref_builder;
mod xref_objects;
mod xref_recovery;
mod xref_stream;
