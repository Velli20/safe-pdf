//! Changes to the object trees of an existing document: its pages, form fields, bookmarks and
//! named destinations.
//!
//! Every such tree links its nodes in both directions, and the types here keep the two in step.
//! They know nothing of fonts, content streams or the file they end up in, which `pdf-writer`
//! adds.
//!
//! - [`EditedObjects`](edited_objects::EditedObjects) looks objects up as edited so far, and
//!   [`ObjectEditor`](object_editor::ObjectEditor) changes them. Both only borrow the document.
//! - [`EditedPageTree`](edited_page_tree::EditedPageTree) keeps the shape of the page tree, so
//!   that a change to one page rewrites few nodes.
//! - [`EditedForm`](edited_form::EditedForm) holds the form. Its fields, groups and widgets are
//!   [`StoredField`](stored_field::StoredField)s, which
//!   [`FieldAncestry`](field_ancestry::FieldAncestry) follows upwards.
//! - [`EditedOutline`](edited_outline::EditedOutline) holds the bookmarks, and
//!   [`EditedDestinations`](edited_destinations::EditedDestinations) the names of places.
//! - [`ObjectCopier`](object_copier::ObjectCopier) copies objects with what they refer to, within
//!   a document or into another one.
#![deny(missing_docs)]
#![warn(unreachable_pub)]

pub mod copied_layers;
pub mod edited_destinations;
pub mod edited_form;
pub mod edited_objects;
pub mod edited_outline;
pub mod edited_page_tree;
mod edited_page_tree_loader;
pub mod entry_changes;
pub mod error;
pub mod field_ancestry;
pub mod field_placement;
pub mod field_references;
pub mod field_renaming;
pub mod name_tree;
pub mod object_copier;
pub mod object_editor;
pub mod outline_links;
pub mod page_copy_report;
pub mod resource_usage;
pub mod search_tree;
mod source_page_tree;
pub mod stored_field;
