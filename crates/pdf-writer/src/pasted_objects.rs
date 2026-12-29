//! Copied objects with everything they use in the document they are pasted into.

use std::{collections::BTreeSet, sync::Arc};

use pdf_content_stream_operators::variants::PdfOperatorVariant;
use pdf_object_reader::object_id::ObjectId;

use crate::{
    copied_layers::CopiedLayers,
    copied_objects::CopiedObjects,
    edited_document::EditedDocument,
    edited_form::EditedForm,
    error::WriteResult,
    named_resource::NamedResource,
    object_copier::{CopyScope, ObjectCopier},
    resource_builder::ResourceBuilder,
    resource_usage::ResourceUsage,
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
        let places = source.destinations(pages.as_slice())?;
        let mut copier = ObjectCopier::new(objects, CopyScope::Import(&places));
        if Arc::ptr_eq(&source.source, &document.source) {
            copier.keep(shared_objects(source, document, resources, open));
        }
        // They lead to everything else in the document.
        for page in pages {
            copier.leave_out(*page);
        }
        for node in EditedForm::read(source)?.nodes(source) {
            copier.leave_out(node);
        }
        let store = &mut document.assets.objects;
        let resources = resources.try_map(|resource| copier.copy_value(resource, store))?;
        copier.copy_pending(store)?;
        CopiedLayers::find(source, &copier)?.write(document)?;
        Ok(Self { copied, resources })
    }

    /// The operators with the names that their resources get in `resources`, to which they are
    /// added.
    pub(crate) fn renamed_for(&self, resources: &mut ResourceBuilder) -> Vec<PdfOperatorVariant> {
        let mut operators = self.copied.operators.clone();
        for NamedResource { category, name } in operators.iter_mut().filter_map(NamedResource::of) {
            if let Some(resource) = self.resources.get(category, name) {
                *name = resources.add(category, resource.clone());
            }
        }
        operators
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
