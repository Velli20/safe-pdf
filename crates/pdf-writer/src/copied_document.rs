//! Copies of whole documents, which leave out the objects nothing refers to.

use pdf_document_edit::{
    edited_objects::EditedObjects,
    object_copier::{CopyScope, ObjectCopier},
};
use pdf_object_writer::{ObjectRef, ObjectStore};

use crate::{error::WriteResult, file_writer::DocumentRoots};

/// The objects of a rewritten document with what its trailer refers to.
pub(crate) struct CopiedDocument {
    /// The objects.
    pub(crate) objects: ObjectStore,
    /// The catalog and information dictionary among them.
    pub(crate) roots: DocumentRoots,
}

impl CopiedDocument {
    /// Copies the objects of `source` reachable from `roots` into a new store.
    ///
    /// # Errors
    /// Fails when no object numbers are left.
    pub(crate) fn new(source: EditedObjects<'_>, roots: DocumentRoots) -> WriteResult<Self> {
        let mut copier = ObjectCopier::new(source, CopyScope::Document);
        let mut objects = ObjectStore::default();
        let catalog = match copier.copy_object(roots.catalog.id(), &mut objects)? {
            Some(catalog) => ObjectRef::from_id(catalog),
            None => objects.reserve()?,
        };
        let information = match roots.information {
            Some(information) => copier
                .copy_object(information.id(), &mut objects)?
                .map(ObjectRef::from_id),
            None => None,
        };
        copier.copy_pending(&mut objects)?;
        Ok(Self {
            objects,
            roots: DocumentRoots {
                catalog,
                information,
            },
        })
    }
}
