//! Reduction of a document to some of its pages.

use std::collections::BTreeSet;

use pdf_object_reader::{
    dictionary::Dictionary, object_id::ObjectId, object_variant::ObjectVariant, pdf_array::PdfArray,
};

use crate::{
    document_destinations::{DocumentDestinations, LinkTarget},
    edited_destinations::EditedDestinations,
    edited_document::EditedDocument,
    edited_form::EditedForm,
    edited_outline::EditedOutline,
    error::WriteResult,
    structure_pruner::StructurePruner,
};

/// Removes what belongs only to removed pages.
pub(crate) struct PageRetainer<'a> {
    /// The document before the pages were removed.
    before: &'a EditedDocument,
    /// Its pages, in order.
    pages: &'a [ObjectId],
    /// The numbers of the objects of the removed pages, and of the annotations only they have.
    removed: BTreeSet<u32>,
    /// Those annotations.
    annotations: BTreeSet<ObjectId>,
}

impl<'a> PageRetainer<'a> {
    /// Compares the pages `before` had with those in `kept`.
    pub(crate) fn new(
        before: &'a EditedDocument,
        pages: &'a [ObjectId],
        kept: &BTreeSet<ObjectId>,
    ) -> Self {
        let reader = before.reader();
        let mut annotations = BTreeSet::new();
        let mut kept_annotations = BTreeSet::new();
        for page in pages {
            let entries: Dictionary = reader.read_indirect(*page).unwrap_or_default();
            let listed: Option<PdfArray> = reader.lenient(&entries, b"Annots");
            let listed = listed
                .into_iter()
                .flatten()
                .filter_map(|element| match element {
                    ObjectVariant::Reference(id) => Some(id),
                    _ => None,
                });
            if kept.contains(page) {
                kept_annotations.extend(listed);
            } else {
                annotations.extend(listed);
            }
        }
        // Several pages may list the same object.
        annotations.retain(|annotation| !kept_annotations.contains(annotation));
        let removed = pages
            .iter()
            .filter(|page| !kept.contains(page))
            .chain(&annotations)
            .map(|object| object.number)
            .collect();
        Self {
            before,
            pages,
            removed,
            annotations,
        }
    }

    /// Removes the annotations, fields, bookmarks, named destinations and structure elements
    /// that belong only to the removed pages from `document`. `named` are its named destinations,
    /// if they were changed.
    ///
    /// # Errors
    /// Fails halfway when something cannot be read or no object numbers are left.
    pub(crate) fn prune(
        &self,
        document: &mut EditedDocument,
        named: &mut Option<EditedDestinations>,
    ) -> WriteResult<()> {
        let destinations = DocumentDestinations::read(self.before, self.pages)?;
        self.prune_named(&destinations, document, named)?;
        self.prune_outline(&destinations, document)?;
        self.prune_fields(document)?;
        for annotation in &self.annotations {
            let objects = &mut document.assets.objects;
            objects.replace(*annotation, ObjectVariant::Null);
        }
        StructurePruner::new(document, &self.removed).prune()
    }

    /// Whether `target` is on a removed page.
    fn is_removed(&self, target: LinkTarget) -> bool {
        matches!(target, LinkTarget::Page(page) if self.removed.contains(&page.number))
    }

    /// Removes the names of places on removed pages.
    fn prune_named(
        &self,
        destinations: &DocumentDestinations<'_>,
        document: &mut EditedDocument,
        named: &mut Option<EditedDestinations>,
    ) -> WriteResult<()> {
        let is_kept = |place: &ObjectVariant| !self.is_removed(destinations.page(place));
        let mut current = match named {
            Some(named) => named.clone(),
            None => EditedDestinations::read(document)?,
        };
        if current.retain(is_kept) {
            *named = Some(current);
        }

        // Documents from before PDF 1.2 have them in a dictionary.
        let catalog = document.catalog()?;
        let old: Option<Dictionary> = document.reader().lenient(&catalog, b"Dests");
        let Some(old) = old else {
            return Ok(());
        };
        let count = old.len();
        let kept: Dictionary = old
            .into_iter()
            .filter(|(_, place)| is_kept(place))
            .collect();
        if kept.len() == count {
            return Ok(());
        }
        document.edit_catalog(|catalog| {
            catalog.insert(b"Dests", ObjectVariant::Dictionary(kept));
        })
    }

    /// Removes the bookmarks that lead to removed pages, unless they hold others.
    fn prune_outline(
        &self,
        destinations: &DocumentDestinations<'_>,
        document: &mut EditedDocument,
    ) -> WriteResult<()> {
        let mut outline = EditedOutline::read(document)?;
        let count = outline.len();
        outline.retain(|bookmark| !self.is_removed(destinations.target(bookmark)));
        if outline.len() == count {
            return Ok(());
        }
        outline.write(document)
    }

    /// Removes the fields that only removed pages display, and their widgets from others.
    fn prune_fields(&self, document: &mut EditedDocument) -> WriteResult<()> {
        let mut form = EditedForm::read(document)?;
        let listed = form.nodes(document);
        let mut is_changed = false;
        for widget in self.annotations.intersection(&listed) {
            is_changed = true;
            let entries: Dictionary = document.reader().read_indirect(*widget)?;
            let field = match entries.get(b"Parent") {
                Some(ObjectVariant::Reference(field)) if entries.get(b"T").is_none() => *field,
                _ => {
                    form.remove_field(*widget, document)?;
                    continue;
                }
            };
            let mut widgets = form.members(Some(field), document)?;
            widgets.retain(|kid| *kid != ObjectVariant::Reference(*widget));
            if widgets.is_empty() {
                form.remove_field(field, document)?;
            } else {
                form.set_members(Some(field), widgets, document)?;
            }
        }
        if is_changed {
            form.remove_xfa();
        }
        form.write(document)
    }
}
