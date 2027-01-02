//! Objects that something in a document leads to.

use std::collections::BTreeSet;

use pdf_content_stream::ContentStream;
use pdf_document_edit::edited_objects::EditedObjects;
use pdf_object_reader::{
    dictionary::Dictionary, object_id::ObjectId, object_variant::ObjectVariant, pdf_name::PdfName,
};

use crate::resource_builder::UsedResources;

/// The entry that leads from a node of a tree to the one above it, and so to unrelated objects.
const PARENT: &[u8] = b"Parent";

/// Collects the objects that values lead to, except through pages.
pub(crate) struct ReachableObjects<'a> {
    /// The objects of the document.
    objects: EditedObjects<'a>,
    /// The pages.
    pages: BTreeSet<ObjectId>,
    /// The objects found.
    found: BTreeSet<ObjectId>,
    /// Whether one of them draws with resources that it does not have, and so with those of
    /// whatever content uses it.
    borrows_resources: bool,
}

impl<'a> ReachableObjects<'a> {
    /// Starts without objects. They are among `objects`, and `pages` are not followed.
    pub(crate) fn new(objects: EditedObjects<'a>, pages: BTreeSet<ObjectId>) -> Self {
        Self {
            objects,
            pages,
            found: BTreeSet::new(),
            borrows_resources: false,
        }
    }

    /// Adds what `value` leads to.
    pub(crate) fn add(&mut self, value: &ObjectVariant) {
        let mut found = Vec::new();
        self.add_references(value, &mut found);
        while let Some(id) = found.pop() {
            if let Some(object) = self.objects.get(id.number) {
                self.add_references(object, &mut found);
            }
        }
    }

    /// Whether `id` was found.
    pub(crate) fn contains(&self, id: ObjectId) -> bool {
        self.found.contains(&id)
    }

    /// The objects found.
    pub(crate) fn into_found(self) -> BTreeSet<ObjectId> {
        self.found
    }

    /// Whether an object found draws with resources that it does not have.
    pub(crate) fn borrows_resources(&self) -> bool {
        self.borrows_resources
    }

    /// Adds the objects `value` refers to, also to `found` when they are new.
    fn add_references(&mut self, value: &ObjectVariant, found: &mut Vec<ObjectId>) {
        let mut pending = vec![value];
        while let Some(value) = pending.pop() {
            let entries = match value {
                ObjectVariant::Reference(id) => {
                    if !self.pages.contains(id) && self.found.insert(*id) {
                        found.push(*id);
                    }
                    continue;
                }
                ObjectVariant::Array(values) => {
                    pending.extend(values.iter());
                    continue;
                }
                ObjectVariant::Dictionary(entries) => entries,
                ObjectVariant::Stream(stream) => &stream.dictionary,
                _ => continue,
            };
            self.borrows_resources |= self.is_borrowing(value, entries);
            let entries = entries.iter().filter(|(key, _)| *key != PARENT);
            pending.extend(entries.map(|(_, value)| value));
        }
    }

    /// Whether `value`, which has `entries`, is a form, tiling pattern or Type 3 font without
    /// resources that names some.
    fn is_borrowing(&self, value: &ObjectVariant, entries: &Dictionary) -> bool {
        if entries.get(b"Resources").is_some() {
            return false;
        }
        let reader = self.objects.reader();
        let subtype: Option<PdfName> = reader.lenient(entries, b"Subtype");
        match subtype.as_ref().map(PdfName::as_bytes) {
            Some(b"Type3") => {
                let glyphs: Option<Dictionary> = reader.lenient(entries, b"CharProcs");
                let glyphs = glyphs.unwrap_or_default();
                glyphs.iter().any(|(_, glyph)| self.names_resources(glyph))
            }
            Some(b"Form") => self.names_resources(value),
            _ if entries.get(b"PatternType").is_some() => self.names_resources(value),
            _ => false,
        }
    }

    /// Whether the content stream `content` uses resources by name.
    fn names_resources(&self, content: &ObjectVariant) -> bool {
        let content: Result<ContentStream, _> = self.objects.reader().read(content);
        content.is_ok_and(|content| {
            UsedResources::of(&content.operators)
                .iter()
                .next()
                .is_some()
        })
    }
}
