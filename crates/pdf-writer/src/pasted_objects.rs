//! Copied objects with everything they use in the document they are pasted into.

use std::{collections::BTreeSet, sync::Arc};

use pdf_document_edit::{
    copied_layers::CopiedLayers,
    edited_form::EditedForm,
    object_copier::{CopyScope, ObjectCopier},
    resource_usage::ResourceUsage,
};
use pdf_object_reader::object_id::ObjectId;

use crate::{
    copied_objects::CopiedObjects, edited_document::EditedDocument, error::WriteResult,
    resource_builder::ResourceBuilder,
};

/// Copied objects as the document they are pasted into can draw them.
pub(crate) struct PastedObjects<'a> {
    /// The objects.
    pub(crate) copied: &'a CopiedObjects,
    /// What they use, in that document, under the names they were copied with.
    pub(crate) resources: ResourceBuilder,
}

impl<'a> PastedObjects<'a> {
    /// Adds what `copied` uses to `document`, unless that has it already. It never shares the
    /// forms `open`, in which the objects could be pasted.
    ///
    /// # Errors
    /// Fails halfway when something cannot be read or no object numbers are left.
    pub(crate) fn add(
        copied: &'a CopiedObjects,
        document: &mut EditedDocument,
        open: &[ObjectId],
    ) -> WriteResult<Self> {
        let CopiedObjects {
            resources,
            source,
            pages,
            ..
        } = copied;
        let pending = source.pending_fonts()?;
        let objects = source.objects().with_pending(&pending);
        let places = source.objects().destinations(pages.as_slice())?;
        let mut copier = ObjectCopier::new(objects, CopyScope::Import(&places));
        if Arc::ptr_eq(&source.source, &document.source) {
            copier.keep(shared_objects(source, document, resources, open));
        }
        // They lead to everything else in the document.
        for page in pages {
            copier.leave_out(*page);
        }
        for node in EditedForm::read(source.objects())?.nodes(source.objects()) {
            copier.leave_out(node);
        }
        let store = &mut document.assets.objects;
        let resources =
            resources.try_map(|resource| WriteResult::Ok(copier.copy_value(resource, store)?))?;
        copier.copy_pending(store)?;
        CopiedLayers::find(source.objects(), &copier)?.write(&mut document.editor())?;
        Ok(Self { copied, resources })
    }
}

/// The numbers of the objects that `resources` of `earlier` lead to and that are the same in
/// `current`, a later or earlier state of that document, with all they lead to. After changes are
/// undone, a number can stand for something else.
fn shared_objects(
    earlier: &EditedDocument,
    current: &EditedDocument,
    resources: &ResourceBuilder,
    excluded: &[ObjectId],
) -> BTreeSet<u32> {
    let mut usage = ResourceUsage::new(earlier.objects());
    usage.add_page(0, &resources.dictionary());
    let is_same = |number: u32| {
        !excluded.iter().any(|id| id.number == number)
            && current
                .assets
                .fonts
                .provides(&earlier.assets.fonts, number)
                .unwrap_or_else(|| earlier.objects().get(number) == current.objects().get(number))
    };
    let found: BTreeSet<u32> = usage.objects().collect();
    let differing = found.iter().copied().filter(|number| !is_same(*number));
    let outdated = usage.users_of(differing);
    found.difference(&outdated).copied().collect()
}
