//! The logical structure of tagged PDF: what the content of a document is, in reading order.
//!
//! A [`StructureTree`] holds [`StructureElement`]s, each with a [`StructureRole`] and its
//! [`StructureContent`]: marked content of pages, annotations and other elements. Pages and
//! annotations are only known by their objects.
//!
//! The tree is a model of what is added to a document. `pdf-writer` fills it and writes it, and
//! `pdf-standards` checks it.
#![deny(missing_docs)]
#![warn(unreachable_pub)]

mod error;
mod marked_content;
mod structure_role;
mod structure_tree;

pub use error::{StructureError, StructureResult};
pub use marked_content::MarkedContent;
pub use structure_role::{HeaderScope, ListNumbering, StructureRole};
pub use structure_tree::{
    CellSpan, StructureContent, StructureElement, StructureElementId, StructureTree,
};
