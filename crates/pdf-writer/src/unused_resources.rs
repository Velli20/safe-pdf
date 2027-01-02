//! Removal of resources that no content uses.

use std::collections::BTreeSet;

use pdf_object_reader::{
    dictionary::Dictionary, object_id::ObjectId, object_variant::ObjectVariant,
    stream::StreamObject,
};

use crate::{
    content_usage::ContentUsage, edited_document::EditedDocument, error::WriteResult,
    page_editor::PageEditor, resource_builder::ResourceBuilder,
};

/// Removes resources that no content uses from resource dictionaries.
pub(crate) struct ResourcePruner<'a> {
    /// What is used.
    usage: &'a ContentUsage,
    /// The resource dictionaries that were done already.
    pruned: BTreeSet<ObjectId>,
    /// How many resources were removed.
    removed: usize,
}

impl<'a> ResourcePruner<'a> {
    /// Prepares to remove what is not in `usage`.
    pub(crate) fn new(usage: &'a ContentUsage) -> Self {
        Self {
            usage,
            pruned: BTreeSet::new(),
            removed: 0,
        }
    }

    /// Removes the resources from the pages of `editor`, the nodes they inherit from and the forms
    /// they draw, and returns how many there were.
    ///
    /// # Errors
    /// Fails halfway when a resource dictionary cannot be read.
    pub(crate) fn run(mut self, editor: PageEditor<'_>) -> WriteResult<usize> {
        let PageEditor { document, tree } = editor;
        tree.edit_nodes(|node| self.prune(document, node))?;
        for page in tree.pages() {
            let mut entries: Dictionary = document.reader().read_indirect(page)?;
            if self.prune(document, &mut entries)? {
                let entries = ObjectVariant::Dictionary(entries);
                document.assets.objects.replace(page, entries);
            }
        }
        for form in &self.usage.forms {
            let mut stream: StreamObject = document.reader().read_indirect(*form)?;
            if self.prune(document, &mut stream.dictionary)? {
                let stream = ObjectVariant::Stream(stream);
                document.assets.objects.replace(*form, stream);
            }
        }
        Ok(self.removed)
    }

    /// Removes unused resources from the `/Resources` in `entries`, and returns whether the
    /// entries themselves changed.
    fn prune(
        &mut self,
        document: &mut EditedDocument,
        entries: &mut Dictionary,
    ) -> WriteResult<bool> {
        let object = entries.reference(b"Resources");
        if let Some(object) = object
            && (self.usage.is_used_elsewhere(object) || !self.pruned.insert(object))
        {
            return Ok(false);
        }
        let resources: Option<ResourceBuilder> =
            document.reader().optional(entries, b"Resources")?;
        let Some(mut resources) = resources else {
            return Ok(false);
        };
        let removed = resources.retain_objects(|id| self.usage.is_used(id));
        if removed == 0 {
            return Ok(false);
        }
        self.removed = self.removed.saturating_add(removed);
        let resources = resources.dictionary();
        let Some(object) = object else {
            entries.insert(b"Resources", resources);
            return Ok(true);
        };
        document.assets.objects.replace(object, resources);
        Ok(false)
    }
}
