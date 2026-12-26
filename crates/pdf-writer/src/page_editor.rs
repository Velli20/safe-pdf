//! Changes to the pages of an existing document.

use std::collections::BTreeSet;

use pdf_document::document::PdfDocument;
use pdf_object_reader::{
    dictionary::Dictionary, object_id::ObjectId, object_variant::ObjectVariant,
};

use crate::{
    content_canvas::ContentCanvas,
    document_assets::DocumentAssets,
    drawn_content::DrawnContent,
    edited_objects::EditedObjects,
    edited_page_tree::{EditedPageTree, KidPosition},
    error::{WriteError, WriteResult},
    existing_content::ExistingContent,
    marked_page::MarkedPage,
    object_ref::ObjectRef,
    page::{Page, PageSetup},
    resource_builder::ResourceBuilder,
    to_pdf_object::ToPdfObject,
};

/// Changes pages, by their index in the document as edited so far.
pub(crate) struct PageEditor<'a> {
    /// The document as it was read.
    pub(crate) document: &'a PdfDocument,
    /// The added and changed objects.
    pub(crate) assets: &'a mut DocumentAssets,
    /// The current page tree.
    pub(crate) tree: &'a mut EditedPageTree,
}

impl PageEditor<'_> {
    /// Draws over the page at `index`.
    pub(crate) fn draw_over(
        self,
        index: usize,
        draw: impl FnOnce(&mut ContentCanvas<'_>) -> WriteResult<()>,
    ) -> WriteResult<()> {
        let ListedPage { position, object } = self.find(index)?;
        let reader = EditedObjects::new(self.document, &self.assets.objects).reader();
        let mut page: Dictionary = reader.read_indirect(object)?;
        let mut resources: ResourceBuilder =
            reader.optional(&page, b"Resources")?.unwrap_or_default();
        for ancestor in self.tree.ancestry(position.parent) {
            if let Some(inherited) = reader.optional(ancestor, b"Resources")? {
                resources.inherit(inherited);
            }
        }

        let existing = ExistingContent::read(&page, &resources, &reader)?;
        drop(reader);

        let used = existing.marked_content.clone();
        let marked_page = MarkedPage::new(ObjectRef::from_id(object), used);
        let drawn = DrawnContent::draw_on_page(marked_page, resources, self.assets, draw)?;
        let objects = &mut self.assets.objects;
        let contents = existing.followed_by(&drawn.operators, objects)?;
        page.insert(b"Contents", contents);
        page.insert(b"Resources", drawn.resources.to_pdf_object(objects)?);
        objects.replace(object, ObjectVariant::Dictionary(page));
        Ok(())
    }

    /// Inserts a page before the one at `index`, or at the end.
    pub(crate) fn insert(
        self,
        index: usize,
        mut setup: PageSetup,
        draw: impl FnOnce(&mut ContentCanvas<'_>) -> WriteResult<()>,
    ) -> WriteResult<ObjectRef<Page>> {
        let position = self
            .tree
            .insertion_point(index)
            .ok_or(WriteError::PageOutOfRange(index))?;
        let parent = self
            .tree
            .object(position.parent)
            .ok_or(WriteError::PageOutOfRange(index))?;
        // Without a crop box of its own, the page would inherit that of its neighbors.
        setup.crop_box.get_or_insert(setup.media_box);
        let page = ObjectRef::from_id(self.assets.objects.allocate()?);
        let marked_page = MarkedPage::new(page, BTreeSet::new());
        let resources = ResourceBuilder::default();
        let content = DrawnContent::draw_on_page(marked_page, resources, self.assets, draw)?;
        let inserted = Page {
            setup,
            parent,
            content,
            annotations: Vec::new(),
        };
        self.assets.objects.fill(page, &inserted)?;
        self.tree.insert(position, page);
        Ok(page)
    }

    /// Removes the page at `index`.
    pub(crate) fn remove(self, index: usize) -> WriteResult<()> {
        let ListedPage { position, object } = self.find(index)?;
        self.tree.remove(position);
        if !self.tree.lists(object) {
            // Links and bookmarks may still refer to the page.
            self.assets.objects.replace(object, ObjectVariant::Null);
            let page = ObjectRef::from_id(object);
            self.assets.structure.forget_page(page);
        }
        Ok(())
    }

    /// Finds the page at `index`.
    fn find(&self, index: usize) -> WriteResult<ListedPage> {
        let position = self
            .tree
            .locate(index)
            .ok_or(WriteError::PageOutOfRange(index))?;
        let object = self
            .tree
            .page(position)
            .ok_or(WriteError::PageOutOfRange(index))?;
        Ok(ListedPage { position, object })
    }
}

/// A page of the edited document.
struct ListedPage {
    /// Its place in the page tree.
    position: KidPosition,
    /// The object holding it.
    object: ObjectId,
}
