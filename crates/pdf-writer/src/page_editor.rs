//! Changes to the pages of an existing document.

use std::{collections::BTreeSet, sync::Arc};

use pdf_annotation_core::{Validate, models::NewAnnotation};
use pdf_content_stream::ContentStream;
use pdf_document::{document::PdfDocument, page_geometry::PageGeometry, revised_page::RevisedPage};
use pdf_graphics::{QuarterTurn, rect::Rect};
use pdf_object_reader::{
    dictionary::Dictionary, object_id::ObjectId, object_variant::ObjectVariant,
};
use pdf_object_writer::{ObjectRef, ObjectStore, ToPdfObject};
use pdf_page_content::PageContent;
use pdf_resources::resources::Resources;
use pdf_text_engine::FontSystem;

use crate::{
    annotation_object::AnnotationObject,
    content_canvas::ContentCanvas,
    content_effects::ContentEffects,
    content_rewriter::ContentRewriter,
    content_sections::ContentSections,
    drawn_content::DrawnContent,
    edited_annotation_list::EditedAnnotationList,
    edited_destinations::EditedDestinations,
    edited_document::EditedDocument,
    edited_page_tree::{EditedPageTree, KidPosition},
    error::{WriteError, WriteResult},
    existing_content::ExistingContent,
    marked_page::MarkedPage,
    page::{Page, PageSetup},
    page_content_editor::PageContentEditor,
    page_copier::{PageCopier, SourcePage},
    page_copy_report::PageCopyReport,
    page_retainer::PageRetainer,
    resource_builder::ResourceBuilder,
    text_rewriter::RewriteContext,
};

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

        let used = existing.effects.marked_content.clone();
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
        mut self,
        index: usize,
        fonts: &FontSystem,
        edit: impl FnOnce(&mut PageContentEditor<'_>) -> WriteResult<T>,
    ) -> WriteResult<T> {
        let page = self.entries(index)?;
        let content = self.read_content(&page, fonts)?;
        let rotation = self.rotation(&self.find(index)?)?;
        let PageEntries {
            object,
            entries,
            resources,
        } = page;
        let operators = &content.stream.operators;
        let sections = ContentSections::read(operators, &resources, &self.document.reader());
        let effects = ContentEffects::of(&sections);
        let used = effects.marked_content.clone();
        let marked_page = MarkedPage::new(ObjectRef::from_id(object), used);

        let assets = &mut self.document.assets;
        let mut editor = PageContentEditor::new(
            &content,
            &sections,
            assets,
            marked_page,
            resources,
            rotation,
        );
        let result = edit(&mut editor);
        let mut changes = editor.into_changes();
        let written = result.and_then(|result| {
            if !changes.is_empty() {
                let context = RewriteContext {
                    assets: &mut self.document.assets,
                    resources: &mut changes.resources,
                    fonts,
                };
                let rewriter = ContentRewriter::new(&content, &sections, context);
                let rewritten = rewriter.rewrite(&changes.objects)?;
                let effects = if rewritten.returns_to_start {
                    effects.undone()
                } else {
                    effects
                };
                let rewritten = effects.follow(rewritten.bytes, &changes.added)?;
                self.replace_content(object, entries, rewritten, &changes.resources)?;
            }
            Ok(result)
        });
        if written.is_err() {
            let structure = &mut self.document.assets.structure;
            structure.forget_marked(changes.added.marked());
        }
        written
    }

    /// Makes `content`, which uses `resources`, the content of the page `page` with `entries`.
    /// Other pages can share its streams and resources, so it gets its own.
    fn replace_content(
        &mut self,
        page: ObjectId,
        mut entries: Dictionary,
        content: Vec<u8>,
        resources: &ResourceBuilder,
    ) -> WriteResult<()> {
        self.document
            .rewrite_contents(page, &mut entries, content)?;
        entries.insert(b"Resources", resources.dictionary());
        let entries = ObjectVariant::Dictionary(entries);
        self.document.assets.objects.replace(page, entries);
        Ok(())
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
        self.tree.inherit_geometry(parent, &mut entries);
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
        self.tree.add(position, page);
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

    /// Removes the pages at all indices but `kept`, with what belongs only to them. `named` are
    /// the named destinations, if they were changed.
    ///
    /// # Errors
    /// Fails halfway when `kept` is empty, there is no page at one of its indices, or something
    /// cannot be read.
    pub(crate) fn retain(
        self,
        kept: &BTreeSet<usize>,
        named: &mut Option<EditedDestinations>,
    ) -> WriteResult<()> {
        let pages = self.tree.pages();
        let last = kept.last().ok_or(WriteError::NoPagesKept)?;
        if *last >= pages.len() {
            return Err(WriteError::PageOutOfRange(*last));
        }
        let kept_pages: BTreeSet<_> = kept
            .iter()
            .filter_map(|index| pages.get(*index).copied())
            .collect();
        let before = self.document.clone();
        // From the last, so that the indices of the others stay the same.
        for index in (0..pages.len()).rev().filter(|index| !kept.contains(index)) {
            PageEditor {
                document: self.document,
                tree: self.tree,
            }
            .remove(index)?;
        }
        PageRetainer::new(&before, &pages, &kept_pages).prune(self.document, named)
    }

    /// Moves the page at `from` so that its index becomes `to`.
    pub(crate) fn relocate(self, from: usize, to: usize) -> WriteResult<()> {
        let source = self.find(from)?;
        self.find(to)?;
        if from == to {
            return Ok(());
        }
        let mut entries = self.standalone_entries(from)?;

        self.tree.remove(source.position);
        // The other pages are at least `to`, so there is such a place.
        let target = self
            .tree
            .insertion_point(to)
            .ok_or(WriteError::PageOutOfRange(to))?;
        self.tree.insert(target, ObjectRef::from_id(source.object));
        if target.parent == source.position.parent {
            return Ok(());
        }
        let parent = self
            .tree
            .object(target.parent)
            .ok_or(WriteError::PageOutOfRange(to))?;
        entries.insert(b"Parent", ObjectVariant::Reference(parent.id()));
        let entries = ObjectVariant::Dictionary(entries);
        self.document.assets.objects.replace(source.object, entries);
        Ok(())
    }

    /// Inserts a copy of the page at `index` after it.
    ///
    /// # Errors
    /// Fails halfway when there is no such page or it cannot be read.
    pub(crate) fn duplicate(self, index: usize) -> WriteResult<PageCopyReport> {
        let page = self.source_page(index)?;
        // The copy shares the content, so that must not be replaced when either page changes.
        self.document.rewritten_contents.remove(&page.object);
        let source = self.document.clone();
        PageCopier::new(&source, None, self.document, self.tree)
            .copy(vec![page], index.saturating_add(1))
    }

    /// Inserts copies of the pages of `source` at the indices `pages` before the page at `index`,
    /// or at the end.
    ///
    /// # Errors
    /// Fails halfway when there are no such pages, one is listed twice or something cannot be
    /// read.
    pub(crate) fn import(
        self,
        index: usize,
        source: Arc<PdfDocument>,
        pages: &[usize],
    ) -> WriteResult<PageCopyReport> {
        let mut source = EditedDocument::new(source);
        let mut tree = EditedPageTree::load(&mut source)?;
        let editor = PageEditor {
            document: &mut source,
            tree: &mut tree,
        };
        let mut listed = BTreeSet::new();
        let mut copied = Vec::with_capacity(pages.len());
        for page in pages {
            let source_page = editor.source_page(*page)?;
            if !listed.insert(source_page.object) {
                return Err(WriteError::PageCopiedTwice(*page));
            }
            copied.push(source_page);
        }
        let destinations = source.destinations(tree.numbered_pages.as_slice())?;
        PageCopier::new(&source, Some(&destinations), self.document, self.tree).copy(copied, index)
    }

    /// Reads the page at `index` for copying it.
    fn source_page(&self, index: usize) -> WriteResult<SourcePage> {
        Ok(SourcePage {
            object: self.find(index)?.object,
            entries: self.standalone_entries(index)?,
        })
    }

    /// Turns the page at `index` clockwise from how it is displayed now.
    pub(crate) fn rotate(self, index: usize, turn: QuarterTurn) -> WriteResult<()> {
        let page = self.find(index)?;
        let rotation = self.rotation(&page)?.then(turn);
        let rotation = rotation.to_pdf_object(&mut self.document.assets.objects)?;
        self.document.edit_dictionary(page.object, |page| {
            page.insert(b"Rotate", rotation);
        })
    }

    /// Shows only `bounds` of the page at `index`.
    pub(crate) fn crop(self, index: usize, bounds: Rect) -> WriteResult<()> {
        let page = self.find(index)?;
        let medium = self.medium(&self.geometry(&page)?);
        let crop_box = Some(bounds.normalized())
            .filter(|bounds| bounds.is_valid())
            .and_then(|bounds| bounds.intersection(&medium))
            .ok_or(WriteError::InvalidCropBox)?;
        let crop_box = crop_box.to_pdf_object(&mut self.document.assets.objects)?;
        self.document.edit_dictionary(page.object, |page| {
            page.insert(b"CropBox", crop_box);
        })
    }

    /// The clockwise turn that `page` is displayed with.
    fn rotation(&self, page: &ListedPage) -> WriteResult<QuarterTurn> {
        let geometry = self.geometry(page)?;
        let rotation: Option<QuarterTurn> = self.document.reader().lenient(&geometry, b"Rotate");
        Ok(rotation.unwrap_or_default())
    }

    /// Reads the entries of `page`, with the geometry it inherits.
    fn geometry(&self, page: &ListedPage) -> WriteResult<Dictionary> {
        let mut entries = self.document.reader().read_indirect(page.object)?;
        self.tree
            .inherit_geometry(page.position.parent, &mut entries);
        Ok(entries)
    }

    /// The bounds of the medium of a page with `geometry`. They are those of US Letter when it
    /// has no usable ones, as when the page is drawn.
    fn medium(&self, geometry: &Dictionary) -> Rect {
        let geometry = PageGeometry {
            media_box: self.document.reader().lenient(geometry, b"MediaBox"),
            ..PageGeometry::default()
        };
        geometry.usable_media_box().unwrap_or(PageGeometry::LETTER)
    }

    /// Reads the entries of the page at `index` so that they mean the same below any node.
    fn standalone_entries(&self, index: usize) -> WriteResult<Dictionary> {
        let parent = self.find(index)?.position.parent;
        let PageEntries {
            mut entries,
            resources,
            ..
        } = self.entries(index)?;
        entries.insert(b"Resources", resources.dictionary());
        self.tree.inherit_geometry(parent, &mut entries);

        // What is still missing could be inherited from another node.
        let medium = self
            .medium(&entries)
            .to_pdf_object(&mut ObjectStore::default())?;
        for (key, default) in [
            (b"MediaBox".as_slice(), medium.clone()),
            (b"CropBox", medium),
            (b"Rotate", ObjectVariant::Integer(0)),
        ] {
            if entries.get(key).is_none() {
                entries.insert(key, default);
            }
        }
        Ok(entries)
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
