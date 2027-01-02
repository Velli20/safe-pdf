//! Changes to the pages of an existing document.

use std::{collections::BTreeSet, sync::Arc};

use pdf_annotation_core::{Validate, models::NewAnnotation};
use pdf_content_stream::ContentStream;
use pdf_document::{document::PdfDocument, page_geometry::PageGeometry, revised_page::RevisedPage};
use pdf_document_edit::{
    edited_destinations::EditedDestinations,
    edited_page_tree::{EditedPageTree, KidPosition},
    entry_changes::EntryChanges,
    page_copy_report::PageCopyReport,
    resource_usage::ResourceUsage,
};
use pdf_graphics::{DisplayedBox, QuarterTurn, Size, rect::Rect, transform::Transform};
use pdf_object_reader::{
    dictionary::Dictionary, object_id::ObjectId, object_variant::ObjectVariant,
};
use pdf_object_writer::{ObjectRef, ObjectStore, ToPdfObject};
use pdf_page_content::{PageContent, PageObjectId};
use pdf_resources::resources::Resources;
use pdf_text_engine::FontSystem;

use crate::{
    annotation_object::AnnotationObject,
    content_builder::ContentBuilder,
    content_canvas::ContentCanvas,
    copied_objects::CopiedObjects,
    drawn_content::DrawnContent,
    edited_annotation_list::EditedAnnotationList,
    edited_document::EditedDocument,
    error::{WriteError, WriteResult},
    existing_content::ExistingContent,
    form_editor::OpenForm,
    form_uses::FormUses,
    marked_page::MarkedPage,
    page::{Page, PageSetup},
    page_content_editor::PageContentEditor,
    page_copier::{PageCopier, SourcePage},
    page_retainer::PageRetainer,
    pasted_objects::PastedObjects,
    resource_builder::ResourceBuilder,
    tab_order::TabOrder,
};

/// Changes pages, by their index in the document as edited so far.
pub(crate) struct PageEditor<'a> {
    /// The document.
    pub(crate) document: &'a mut EditedDocument,
    /// The current page tree.
    pub(crate) tree: &'a mut EditedPageTree,
}

impl PageEditor<'_> {
    /// Draws over or below the content of the page at `index`. What is drawn below has to restore
    /// the graphics state.
    pub(crate) fn draw_layer(
        self,
        index: usize,
        layer: PageLayer,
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
        let content = ContentBuilder::new(Some(marked_page));
        let assets = &mut self.document.assets;
        let drawn = assets.draw_content(content, resources, draw)?;
        let objects = &mut assets.objects;
        let contents = match layer {
            PageLayer::Above => existing.followed_by(&drawn.operators, objects)?,
            PageLayer::Below => existing.preceded_by(drawn.operators, objects)?,
        };
        page.insert(b"Contents", contents);
        page.insert(b"Resources", drawn.resources.to_pdf_object(objects)?);
        objects.replace(object, ObjectVariant::Dictionary(page));
        Ok(())
    }

    /// Reads the objects that `page` draws.
    pub(crate) fn read_content(
        &self,
        page: &PageEntries,
        fonts: &FontSystem,
    ) -> WriteResult<PageContent> {
        let pending = self.document.pending_fonts()?;
        let reader = self.document.objects().with_pending(&pending).reader();
        let stream: Option<ContentStream> = reader.optional(&page.entries, b"Contents")?;
        let resources: Resources = reader.read(&page.resources.dictionary())?;
        let stream = stream.unwrap_or_default();
        Ok(PageContent::read(stream, &resources, fonts))
    }

    /// Reads the objects that a form draws, which `path` leads to from the page at `index`; those
    /// that the page draws when the path is empty.
    pub(crate) fn content(
        &self,
        index: usize,
        path: &[PageObjectId],
        fonts: &FontSystem,
    ) -> WriteResult<PageContent> {
        Ok(OpenForm::open(self, index, path, fonts)?
            .into_drawn()
            .content)
    }

    /// The indices of the pages that lead to the form at the end of `path` on the page at `index`;
    /// only that page when the path is empty.
    ///
    /// # Errors
    /// Fails when there is no such page or form, or a page cannot be read.
    pub(crate) fn pages_with_form(
        &self,
        index: usize,
        path: &[PageObjectId],
        fonts: &FontSystem,
    ) -> WriteResult<BTreeSet<usize>> {
        let Some(form) = OpenForm::open(self, index, path, fonts)?.object() else {
            return Ok(BTreeSet::from([index]));
        };
        let mut usage = ResourceUsage::new(self.document.objects());
        for page in 0..self.tree.pages().len() {
            usage.add_page(page, &self.entries(page)?.resources.dictionary());
        }
        let mut pages = usage.pages_of(form.number);
        pages.insert(index);
        Ok(pages)
    }

    /// Changes what a form draws, which `path` leads to from the page at `index`, for `uses`; or
    /// what the page draws when the path is empty.
    pub(crate) fn edit_content<T>(
        self,
        index: usize,
        path: &[PageObjectId],
        uses: FormUses,
        fonts: &FontSystem,
        edit: impl FnOnce(&mut PageContentEditor<'_>) -> WriteResult<T>,
    ) -> WriteResult<T> {
        let open = OpenForm::open(&self, index, path, fonts)?;
        open.edit(self.document, uses, fonts, edit)
    }

    /// Copies the objects `ids` of the page at `index`, or of the form that `path` leads to.
    pub(crate) fn copy_objects(
        &self,
        index: usize,
        path: &[PageObjectId],
        ids: &[PageObjectId],
        fonts: &FontSystem,
    ) -> WriteResult<CopiedObjects> {
        let drawn = OpenForm::open(self, index, path, fonts)?.into_drawn();
        CopiedObjects::new(drawn, ids, self.document.clone(), self.tree.pages(), fonts)
    }

    /// Draws `copied`, mapped through `matrix`, above the page at `index`, or in the form that
    /// `path` leads to, for `uses`.
    ///
    /// # Errors
    /// Fails halfway when there is no such page or form, something cannot be read or the content
    /// cannot be written.
    pub(crate) fn paste_objects(
        self,
        index: usize,
        path: &[PageObjectId],
        uses: FormUses,
        copied: &CopiedObjects,
        matrix: &Transform,
        fonts: &FontSystem,
    ) -> WriteResult<()> {
        let open = OpenForm::open(&self, index, path, fonts)?;
        let pasted = PastedObjects::add(copied, self.document, &open.objects())?;
        if copied.has_form {
            // It can be drawn elsewhere too.
            self.document.single_use_forms.clear();
        }
        open.edit(self.document, uses, fonts, |page| {
            page.paste(&pasted, matrix)
        })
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
    pub(crate) fn entries(&self, index: usize) -> WriteResult<PageEntries> {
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
        let assets = &mut self.document.assets;
        let page = ObjectRef::from_id(assets.objects.allocate()?);
        let marked_page = MarkedPage::new(page, BTreeSet::new());
        let content = ContentBuilder::new(Some(marked_page));
        let content = assets.draw_content(content, ResourceBuilder::default(), draw)?;
        let inserted = Page {
            setup,
            parent: ObjectRef::from_id(parent),
            content,
            annotations: Vec::new(),
        };
        if let Err(error) = assets.objects.fill(page, &inserted) {
            assets.structure.forget_page(page.id());
            return Err(error.into());
        }
        self.tree.add(position, page.id());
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
            self.document.assets.structure.forget_page(object);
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
        self.tree.insert(target, source.object);
        if target.parent == source.position.parent {
            return Ok(());
        }
        self.tree
            .node(target.parent)
            .ok_or(WriteError::PageOutOfRange(to))?
            .adopt(&mut entries);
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
        self.document.single_use_forms.clear();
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
        let mut tree = EditedPageTree::load(&mut source.editor())?;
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
        let destinations = source
            .objects()
            .destinations(tree.numbered_pages.as_slice())?;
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

    /// Turns the content of the page at `index` back by the clockwise angle `skew` in degrees.
    pub(crate) fn straighten(self, index: usize, skew: f32) -> WriteResult<()> {
        const LARGEST_SKEW: f32 = 45.0;

        if !skew.is_finite() || skew.abs() >= LARGEST_SKEW {
            return Err(WriteError::InvalidSkew(skew));
        }
        let geometry = self.geometry(&self.find(index)?)?;
        let geometry: PageGeometry = self
            .document
            .reader()
            .read(&ObjectVariant::Dictionary(geometry))?;
        let visible = geometry.visible_box().unwrap_or(PageGeometry::LETTER);
        let Size { width, height } = visible.size();
        let x = visible.left + width / 2.0;
        let y = visible.top + height / 2.0;
        // Page coordinates grow upwards, which makes positive angles counterclockwise.
        let mut matrix = Transform::from_translate(-x, -y);
        matrix.rotate(skew.to_radians()).translate(x, y);

        let PageEntries {
            object,
            entries: mut page,
            resources,
        } = self.entries(index)?;
        let existing = ExistingContent::read(&page, &resources, &self.document.reader())?;
        let objects = &mut self.document.assets.objects;
        page.insert(b"Contents", existing.transformed(&matrix, objects)?);
        objects.replace(object, ObjectVariant::Dictionary(page));
        Ok(())
    }

    /// The order in which the tab key goes through the annotations of the page at `index`, if
    /// it states one.
    pub(crate) fn tab_order(&self, index: usize) -> WriteResult<Option<TabOrder>> {
        let page = self.find(index)?;
        let reader = self.document.reader();
        let entries: Dictionary = reader.read_indirect(page.object)?;
        Ok(reader.lenient(&entries, b"Tabs"))
    }

    /// Sets the order in which the tab key goes through the annotations of the page at
    /// `index`, or leaves it to the viewer.
    pub(crate) fn set_tab_order(self, index: usize, order: Option<TabOrder>) -> WriteResult<()> {
        let page = self.find(index)?;
        let objects = &mut self.document.assets.objects;
        let order = order
            .map(|order| order.to_pdf_object(objects))
            .transpose()?;
        let mut changes = EntryChanges::default();
        changes.put(b"Tabs", order);
        self.document
            .edit_dictionary(page.object, |page| changes.apply(page))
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

    /// The clockwise turn that the page at `index` is displayed with.
    pub(crate) fn displayed_rotation(&self, index: usize) -> WriteResult<QuarterTurn> {
        self.rotation(&self.find(index)?)
    }

    /// The clockwise turn that `page` is displayed with.
    fn rotation(&self, page: &ListedPage) -> WriteResult<QuarterTurn> {
        let geometry = self.geometry(page)?;
        let rotation: Option<QuarterTurn> = self.document.reader().lenient(&geometry, b"Rotate");
        Ok(rotation.unwrap_or_default())
    }

    /// The box that the page at `index` is displayed with.
    ///
    /// # Errors
    /// Fails when there is no such page, it cannot be read, or its box is not finite.
    pub(crate) fn displayed_box(&self, index: usize) -> WriteResult<DisplayedBox> {
        let entries = self.geometry(&self.find(index)?)?;
        let reader = self.document.reader();
        let geometry = PageGeometry {
            media_box: reader.lenient(&entries, b"MediaBox"),
            crop_box: reader.lenient(&entries, b"CropBox"),
            rotation: reader.lenient(&entries, b"Rotate"),
        };
        geometry.displayed_box().ok_or(WriteError::InvalidPlacement)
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
        geometry.media_bounds()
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

/// Where something is drawn on an existing page.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PageLayer {
    /// Above the existing content.
    Above,
    /// Below the existing content.
    Below,
}

/// What the object of a page holds.
pub(crate) struct PageEntries {
    /// The object.
    pub(crate) object: ObjectId,
    /// Its entries.
    pub(crate) entries: Dictionary,
    /// Its resources, including inherited ones.
    pub(crate) resources: ResourceBuilder,
}

impl PageEntries {
    /// Makes `edited` the content of the page. Other pages can share its streams and resources,
    /// so it gets its own.
    ///
    /// # Errors
    /// Fails when no object numbers are left.
    pub(crate) fn replace_content(
        self,
        document: &mut EditedDocument,
        edited: DrawnContent,
    ) -> WriteResult<()> {
        let mut entries = self.entries;
        document.rewrite_contents(self.object, &mut entries, edited.operators)?;
        entries.insert(b"Resources", edited.resources.dictionary());
        let entries = ObjectVariant::Dictionary(entries);
        document.assets.objects.replace(self.object, entries);
        Ok(())
    }
}

/// A page of the edited document.
struct ListedPage {
    /// Its place in the page tree.
    position: KidPosition,
    /// The object holding it.
    object: ObjectId,
}
