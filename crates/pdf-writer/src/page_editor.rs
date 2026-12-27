//! Changes to the pages of an existing document.

use std::collections::BTreeSet;

use pdf_annotation_core::{Validate, models::NewAnnotation};
use pdf_content_stream::ContentStream;
use pdf_document::revised_page::RevisedPage;
use pdf_object_reader::{
    dictionary::Dictionary, object_id::ObjectId, object_variant::ObjectVariant,
};
use pdf_page_content::PageContent;
use pdf_resources::resources::Resources;
use pdf_text_engine::FontSystem;

use crate::{
    annotation_object::AnnotationObject,
    content_canvas::ContentCanvas,
    content_rewriter::ContentRewriter,
    drawn_content::DrawnContent,
    edited_annotation_list::EditedAnnotationList,
    edited_document::EditedDocument,
    edited_page_tree::{EditedPageTree, KidPosition},
    error::{WriteError, WriteResult},
    existing_content::ExistingContent,
    marked_page::MarkedPage,
    object_ref::ObjectRef,
    page::{Page, PageSetup},
    page_content_editor::PageContentEditor,
    resource_builder::ResourceBuilder,
    text_rewriter::RewriteContext,
    to_pdf_object::ToPdfObject,
};

/// The entries besides `/Resources` that a page takes from the nodes above it.
const INHERITED_GEOMETRY: [&[u8]; 3] = [b"MediaBox", b"CropBox", b"Rotate"];

/// Changes pages, by their index in the document as edited so far.
pub(crate) struct PageEditor<'a> {
    /// The document.
    pub(crate) document: &'a mut EditedDocument,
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
        let PageEntries {
            object,
            entries: mut page,
            resources,
        } = self.entries(index)?;
        let existing = ExistingContent::read(&page, &resources, &self.document.reader())?;

        let used = existing.marked_content.clone();
        let marked_page = MarkedPage::new(ObjectRef::from_id(object), used);
        let drawn =
            DrawnContent::draw_on_page(marked_page, resources, &mut self.document.assets, draw)?;
        let objects = &mut self.document.assets.objects;
        let contents = existing.followed_by(&drawn.operators, objects)?;
        page.insert(b"Contents", contents);
        page.insert(b"Resources", drawn.resources.to_pdf_object(objects)?);
        objects.replace(object, ObjectVariant::Dictionary(page));
        Ok(())
    }

    /// Reads the objects that the page at `index` draws.
    pub(crate) fn content(&self, index: usize, fonts: &FontSystem) -> WriteResult<PageContent> {
        self.read_content(&self.entries(index)?, fonts)
    }

    /// Reads the objects that `page` draws.
    fn read_content(&self, page: &PageEntries, fonts: &FontSystem) -> WriteResult<PageContent> {
        let pending = self.document.pending_fonts()?;
        let reader = self.document.objects().with_pending(&pending).reader();
        let stream: Option<ContentStream> = reader.optional(&page.entries, b"Contents")?;
        let resources: Resources = reader.read(&page.resources.dictionary())?;
        let stream = stream.unwrap_or_default();
        Ok(PageContent::read(stream, &resources, fonts))
    }

    /// Changes what the page at `index` draws.
    pub(crate) fn edit_content<T>(
        self,
        index: usize,
        fonts: &FontSystem,
        edit: impl FnOnce(&mut PageContentEditor<'_>) -> WriteResult<T>,
    ) -> WriteResult<T> {
        let mut page = self.entries(index)?;
        let content = self.read_content(&page, fonts)?;
        let assets = &mut self.document.assets;
        let mut editor = PageContentEditor::new(&content, assets);
        let result = edit(&mut editor)?;
        let edits = editor.into_edits();
        if edits.is_empty() {
            return Ok(result);
        }

        let context = RewriteContext {
            assets,
            resources: &mut page.resources,
            fonts,
        };
        let rewritten = ContentRewriter::new(&content, context).apply(&edits)?;
        // Other pages can share the streams and resources, so the page gets its own.
        let mut entries = page.entries;
        self.document
            .rewrite_contents(page.object, &mut entries, rewritten)?;
        entries.insert(b"Resources", page.resources.dictionary());
        let entries = ObjectVariant::Dictionary(entries);
        self.document.assets.objects.replace(page.object, entries);
        Ok(result)
    }

    /// Reads the page at `index` for drawing it.
    pub(crate) fn revised_page(&self, index: usize) -> WriteResult<RevisedPage> {
        let parent = self.find(index)?.position.parent;
        let PageEntries {
            object,
            mut entries,
            resources,
        } = self.entries(index)?;
        entries.insert(b"Resources", resources.dictionary());
        for ancestor in self.tree.ancestry(parent) {
            for key in INHERITED_GEOMETRY {
                if entries.get(key).is_none()
                    && let Some(inherited) = ancestor.get(key)
                {
                    entries.insert(key, inherited.clone());
                }
            }
        }
        let objects = self.document.revised_objects()?;
        Ok(RevisedPage::read(object, entries, objects)?)
    }

    /// Reads the entries of the page at `index`, with the resources it inherits.
    fn entries(&self, index: usize) -> WriteResult<PageEntries> {
        let ListedPage { position, object } = self.find(index)?;
        let reader = self.document.reader();
        let entries: Dictionary = reader.read_indirect(object)?;
        let mut resources: ResourceBuilder =
            reader.optional(&entries, b"Resources")?.unwrap_or_default();
        for ancestor in self.tree.ancestry(position.parent) {
            if let Some(inherited) = reader.optional(ancestor, b"Resources")? {
                resources.inherit(inherited);
            }
        }
        Ok(PageEntries {
            object,
            entries,
            resources,
        })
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
        let page = ObjectRef::from_id(self.document.assets.objects.allocate()?);
        let marked_page = MarkedPage::new(page, BTreeSet::new());
        let resources = ResourceBuilder::default();
        let content =
            DrawnContent::draw_on_page(marked_page, resources, &mut self.document.assets, draw)?;
        let inserted = Page {
            setup,
            parent,
            content,
            annotations: Vec::new(),
        };
        self.document.assets.objects.fill(page, &inserted)?;
        self.tree.insert(position, page);
        Ok(page)
    }

    /// Adds `links` to `page`, above its other annotations, and returns their objects in the
    /// same order.
    pub(crate) fn add_links(
        self,
        page: ObjectRef<Page>,
        links: &[NewAnnotation],
    ) -> WriteResult<Vec<ObjectRef<AnnotationObject>>> {
        if links.is_empty() {
            return Ok(Vec::new());
        }
        let mut annotations = EditedAnnotationList::load(page.id(), true, self.document);
        let mut added = Vec::with_capacity(links.len());
        for link in links {
            link.content.validate()?;
            let assets = &mut self.document.assets;
            let link = AnnotationObject::drawn(link, page, None, assets)?;
            let link = assets.objects.add(&link)?;
            annotations.append(link);
            added.push(link);
        }
        annotations.write(self.document)?;
        self.document.edit_dictionary(page.id(), |page| {
            // Makes the tab key follow the logical structure.
            page.insert(b"Tabs", ObjectVariant::name_from_bytes(b"S"));
        })?;
        Ok(added)
    }

    /// Removes the page at `index`.
    pub(crate) fn remove(self, index: usize) -> WriteResult<()> {
        let ListedPage { position, object } = self.find(index)?;
        self.tree.remove(position);
        if !self.tree.lists(object) {
            // Links and bookmarks may still refer to the page.
            self.document
                .assets
                .objects
                .replace(object, ObjectVariant::Null);
            let page = ObjectRef::from_id(object);
            self.document.assets.structure.forget_page(page);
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

/// What the object of a page holds.
struct PageEntries {
    /// The object.
    object: ObjectId,
    /// Its entries.
    entries: Dictionary,
    /// Its resources, including inherited ones.
    resources: ResourceBuilder,
}

/// A page of the edited document.
struct ListedPage {
    /// Its place in the page tree.
    position: KidPosition,
    /// The object holding it.
    object: ObjectId,
}
