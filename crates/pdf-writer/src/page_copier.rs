//! Copies of pages, within a document or from another one.

use pdf_object_reader::{
    dictionary::Dictionary, object_id::ObjectId, object_variant::ObjectVariant, pdf_array::PdfArray,
};
use pdf_object_writer::ObjectRef;

use crate::{
    copied_annotation::CopiedAnnotation,
    copied_fields::CopiedFields,
    copied_form_fonts::CopiedFormFonts,
    copied_layers::CopiedLayers,
    document_destinations::{DocumentDestinations, LinkTarget},
    edited_document::EditedDocument,
    edited_form::EditedForm,
    edited_outline::EditedOutline,
    edited_page_tree::EditedPageTree,
    error::{WriteError, WriteResult},
    object_copier::{CopyScope, ObjectCopier},
    page_copy_report::PageCopyReport,
};

/// The entries of a page that lead to its place in the document or to other pages.
const PLACE_ENTRIES: [&[u8]; 4] = [b"Parent", b"Annots", b"B", b"StructParents"];

/// A page to copy.
pub(crate) struct SourcePage {
    /// The object holding it.
    pub(crate) object: ObjectId,
    /// Its entries, including inherited ones.
    pub(crate) entries: Dictionary,
}

/// A copy of a page that has not been written yet.
struct CopiedPage {
    /// The copy.
    target: ObjectId,
    /// The entries of the original, without those in [`PLACE_ENTRIES`].
    entries: Dictionary,
    /// The copies of its annotations.
    annotations: Vec<ObjectId>,
}

/// Copies pages into a document.
pub(crate) struct PageCopier<'a> {
    /// The document copied from. For copies within a document, this is its earlier state.
    source: &'a EditedDocument,
    /// Finds places in the source, when that is another document.
    destinations: Option<&'a DocumentDestinations<'a>>,
    /// Copies the objects.
    copier: ObjectCopier<'a>,
    /// The document copied to.
    document: &'a mut EditedDocument,
    /// Its page tree.
    tree: &'a mut EditedPageTree,
    /// What is not the same on the copies.
    report: PageCopyReport,
}

impl<'a> PageCopier<'a> {
    /// Prepares to copy pages from `source` to `document`, which has the page tree `tree`.
    /// `destinations` are those of `source` when it is another document. The copies share fonts
    /// and other resources with the originals when it is not.
    pub(crate) fn new(
        source: &'a EditedDocument,
        destinations: Option<&'a DocumentDestinations<'a>>,
        document: &'a mut EditedDocument,
        tree: &'a mut EditedPageTree,
    ) -> Self {
        let scope = destinations.map_or(CopyScope::Assigned, CopyScope::Import);
        Self {
            source,
            destinations,
            copier: ObjectCopier::new(source.objects(), scope),
            document,
            tree,
            report: PageCopyReport::default(),
        }
    }

    /// Inserts copies of `pages` before the page at `index`, or at the end.
    ///
    /// # Errors
    /// Fails halfway, when `index` is past the end, something cannot be read or no object
    /// numbers are left.
    pub(crate) fn copy(
        mut self,
        pages: Vec<SourcePage>,
        index: usize,
    ) -> WriteResult<PageCopyReport> {
        let is_import = self.destinations.is_some();
        let source_form = EditedForm::read(self.source)?;
        let mut form = EditedForm::read(self.document)?;

        // Objects can refer to each other, so all get a number before any is copied.
        let mut annotations = Vec::new();
        let pages = self.assign_pages(pages, &mut annotations)?;
        let mut fields = CopiedFields::new(self.source.reader(), is_import.then_some(&source_form));
        for annotation in annotations.iter_mut().filter(|copy| copy.is_widget()) {
            fields.add_widget(
                annotation,
                &mut self.copier,
                self.document,
                &mut self.report,
            )?;
        }
        if let Some(destinations) = self.destinations {
            self.leave_out_rest(&source_form, destinations);
            self.count_lost_links(&annotations, destinations);
        }

        let source_fonts = if is_import {
            source_form.fonts(self.source).unwrap_or_default()
        } else {
            Dictionary::default()
        };
        let mut fonts = CopiedFormFonts::new(
            self.source.reader(),
            source_fonts,
            form.fonts(self.document)?,
        );
        for annotation in annotations {
            annotation.write(&mut fonts, &mut self.copier, self.document)?;
        }
        self.write_pages(pages, index)?;

        if !fields.is_empty() {
            fields.write(
                &mut form,
                &mut fonts,
                &mut self.copier,
                self.document,
                &mut self.report,
            )?;
            fonts.finish(&mut form, self.document)?;
            form.remove_xfa();
            let needs_appearances = source_form.entries().get(b"NeedAppearances");
            if needs_appearances == Some(&ObjectVariant::Boolean(true)) {
                form.request_appearances();
            }
            form.write(self.document)?;
        }
        if let Some(destinations) = self.destinations {
            self.copy_outline(destinations)?;
        }
        self.copier
            .copy_pending(&mut self.document.assets.objects)?;
        if is_import {
            CopiedLayers::find(self.source, &self.copier)?.write(self.document)?;
        }
        Ok(self.report)
    }

    /// Assigns objects to the copies of `pages` and of their annotations, which are added to
    /// `annotations`.
    fn assign_pages(
        &mut self,
        pages: Vec<SourcePage>,
        annotations: &mut Vec<CopiedAnnotation>,
    ) -> WriteResult<Vec<CopiedPage>> {
        let reader = self.source.reader();
        let added_tags = self.source.assets.structure.tagged_objects();
        let mut copies = Vec::with_capacity(pages.len());
        for SourcePage {
            object,
            mut entries,
        } in pages
        {
            let target = self.document.assets.objects.allocate()?;
            self.copier.assign(object, target);
            self.report.lost_tags |=
                entries.get(b"StructParents").is_some() || added_tags.contains(&object);
            let listed: Option<PdfArray> = reader.lenient(&entries, b"Annots");
            for key in PLACE_ENTRIES {
                entries.take(key);
            }

            let mut copied = Vec::new();
            for element in listed.into_iter().flatten() {
                let original = match element {
                    ObjectVariant::Reference(id) => Some(id),
                    _ => None,
                };
                if let Some(known) = original.and_then(|id| self.copier.copy_of(id)) {
                    copied.push(known);
                    continue;
                }
                let Ok(entries) = reader.read::<Dictionary>(&element) else {
                    continue;
                };
                let annotation = self.document.assets.objects.allocate()?;
                if let Some(original) = original {
                    self.copier.assign(original, annotation);
                }
                copied.push(annotation);
                annotations.push(CopiedAnnotation {
                    target: annotation,
                    page: target,
                    field: None,
                    entries,
                });
            }
            copies.push(CopiedPage {
                target,
                entries,
                annotations: copied,
            });
        }
        Ok(copies)
    }

    /// Makes references to the pages and fields that are not copied lead nowhere, since they
    /// lead to everything else in the other document.
    fn leave_out_rest(&mut self, form: &EditedForm, destinations: &DocumentDestinations<'_>) {
        for page in destinations.pages() {
            self.copier.leave_out(*page);
        }
        for node in form.nodes(self.source) {
            self.copier.leave_out(node);
        }
    }

    /// Counts the links among `annotations` that lead to a place that is not copied.
    fn count_lost_links(
        &mut self,
        annotations: &[CopiedAnnotation],
        destinations: &DocumentDestinations<'_>,
    ) {
        self.report.lost_links = annotations
            .iter()
            .filter(
                |annotation| match destinations.target(&annotation.entries) {
                    LinkTarget::Page(page) => self.copier.copy_of(page).is_none(),
                    LinkTarget::Missing => true,
                    LinkTarget::Other => false,
                },
            )
            .count();
    }

    /// Writes the copied pages and lists them from `index` on.
    fn write_pages(&mut self, pages: Vec<CopiedPage>, index: usize) -> WriteResult<()> {
        for (offset, page) in pages.into_iter().enumerate() {
            let index = index.saturating_add(offset);
            let position = self
                .tree
                .insertion_point(index)
                .ok_or(WriteError::PageOutOfRange(index))?;
            let parent = self
                .tree
                .object(position.parent)
                .ok_or(WriteError::PageOutOfRange(index))?;
            let objects = &mut self.document.assets.objects;
            let mut copy = self.copier.copy_dictionary(&page.entries, objects)?;
            copy.insert(b"Parent", ObjectVariant::Reference(parent.id()));
            if !page.annotations.is_empty() {
                let annotations = page.annotations.into_iter().map(ObjectVariant::Reference);
                copy.insert(b"Annots", ObjectVariant::Array(annotations.collect()));
            }
            objects.replace(page.target, ObjectVariant::Dictionary(copy));
            self.tree.insert(position, ObjectRef::from_id(page.target));
        }
        Ok(())
    }

    /// Copies the bookmarks that lead to the copied pages.
    fn copy_outline(&mut self, destinations: &DocumentDestinations<'_>) -> WriteResult<()> {
        let source = EditedOutline::read(self.source)?;
        if source.is_empty() {
            return Ok(());
        }
        let mut outline = EditedOutline::read(self.document)?;
        let count = outline.len();
        outline.append(source, destinations, &mut self.copier, self.document)?;
        if outline.len() == count {
            return Ok(());
        }
        outline.write(self.document)
    }
}
