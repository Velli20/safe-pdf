//! The logical structure of tagged PDF: what the content of a document is, in reading order.
//!
//! A [`StructureTree`] holds [`StructureElement`]s, each with a [`StructureRole`] and its
//! [`StructureContent`]: marked content of pages, annotations and other elements. Pages and
//! annotations are only known by their objects.
//!
//! The tree is a model of what is added to a document. `pdf-writer` fills it and writes it, and
//! `pdf-standards` checks it. Elements of a tree can be changed, moved to another
//! [`StructurePlace`] and dissolved.
//!
//! [`DocumentStructure::read`] reads the tree of an existing document, with the content of each page
//! in reading order.
#![deny(missing_docs)]
#![warn(unreachable_pub)]

mod document_structure;
mod element_attributes;
mod element_entries;
mod error;
mod marked_content;
mod parent_entries;
mod role_resolver;
mod structure_edit;
mod structure_reader;
mod structure_role;
mod structure_tree;

pub use document_structure::{DocumentStructure, ElementSource, TaggedContent};
pub use error::{StructureError, StructureResult};
pub use marked_content::MarkedContent;
pub use structure_edit::StructurePlace;
pub use structure_role::{HeaderScope, ListNumbering, StructureRole};
pub use structure_tree::{
    CellSpan, StructureContent, StructureElement, StructureElementId, StructureTree,
};
