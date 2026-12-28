//! Removal of the logical structure of removed pages.

use std::{collections::BTreeSet, iter};

use pdf_object_reader::{
    ObjectReader, dictionary::Dictionary, object_id::ObjectId, object_variant::ObjectVariant,
    pdf_array::PdfArray, pdf_name::PdfName,
};
use pdf_object_writer::DictionaryEncoder;

use crate::{
    edited_document::EditedDocument, edited_objects::EditedObjects, error::WriteResult,
    name_tree::NameTree, parent_tree::ParentTree, structure_root::StructureNode,
    structure_tree::StructureElement,
};

/// What a kid of a structure element is.
enum KidKind {
    /// Another element.
    Element,
    /// Content that was removed.
    Removed,
    /// Anything else.
    Kept,
}

/// Where an element is listed.
#[derive(Clone, Copy)]
struct ListedKid {
    /// The index of the element above.
    parent: usize,
    /// The index among its kids.
    position: usize,
}

/// A structure element, or the root of the tree.
struct PrunedElement {
    /// Where it is listed; `None` for the root.
    listed: Option<ListedKid>,
    /// The object holding it; `None` when it is stored within the element above.
    object: Option<ObjectId>,
    /// The entries.
    entries: Dictionary,
    /// The kids; `None` for those that are removed.
    kids: Vec<Option<ObjectVariant>>,
    /// Whether the kids differ from those in the document.
    is_changed: bool,
}

/// An element that has not been read yet.
struct PendingElement {
    /// The reference to it, or the element.
    value: ObjectVariant,
    /// Where it is listed.
    listed: Option<ListedKid>,
    /// The page of content that names none, which an element above can state.
    page: Option<ObjectId>,
}

/// Removes the structure elements that only describe removed content.
pub(crate) struct StructurePruner<'a> {
    /// The document, whose removed pages and annotations are gone already.
    document: &'a mut EditedDocument,
    /// The numbers of the objects of removed pages and annotations.
    removed: &'a BTreeSet<u32>,
    /// The elements, each after the one above it.
    elements: Vec<PrunedElement>,
}

impl<'a> StructurePruner<'a> {
    /// Prepares to remove what describes the objects numbered `removed` from `document`.
    pub(crate) fn new(document: &'a mut EditedDocument, removed: &'a BTreeSet<u32>) -> Self {
        Self {
            document,
            removed,
            elements: Vec::new(),
        }
    }

    /// Removes the elements.
    ///
    /// # Errors
    /// Fails when the catalog cannot be read or no object numbers are left.
    pub(crate) fn prune(mut self) -> WriteResult<()> {
        let Some(root) = self.document.structure_node()? else {
            return Ok(());
        };
        let identifiers = root.entries.get(b"IDTree").cloned();
        self.read(&root);
        let Some(entries) = self.remove_elements() else {
            return Ok(());
        };

        let reader = self.document.reader();
        let mut names: NameTree<StructureElement> = NameTree::read(identifiers.as_ref(), &reader);
        names
            .entries
            .retain(|_, element| self.document.has_object(element.id()));
        let mut parents = ParentTree::read(&entries, iter::empty(), &reader);
        parents.retain(|parents| match reader.read::<PdfArray>(parents) {
            Ok(elements) => elements.iter().any(|element| match element {
                ObjectVariant::Reference(id) => self.document.has_object(*id),
                _ => false,
            }),
            Err(_) => match parents {
                ObjectVariant::Reference(id) => self.document.has_object(*id),
                _ => true,
            },
        });
        drop(reader);

        let objects = &mut self.document.assets.objects;
        let mut encoder = DictionaryEncoder::extending(entries, objects);
        encoder.indirect(b"ParentTree", &parents)?;
        encoder.entry(b"ParentTreeNextKey", &parents.next_key)?;
        let mut entries = encoder.into_dictionary();
        entries.take(b"IDTree");
        if !names.is_empty() {
            let names = objects.add(&names)?;
            entries.insert(b"IDTree", ObjectVariant::Reference(names.id()));
        }
        objects.replace(root.object, ObjectVariant::Dictionary(entries));
        self.document.edit_catalog(|catalog| {
            catalog.insert(b"StructTreeRoot", ObjectVariant::Reference(root.object));
        })
    }

    /// Reads the elements below `root`, without the content that was removed. What is damaged
    /// stays as it is.
    fn read(&mut self, root: &StructureNode) {
        let reader = self.document.reader();
        let mut visited = BTreeSet::from([root.object.number]);
        let mut pending = vec![PendingElement {
            value: ObjectVariant::Dictionary(root.entries.clone()),
            listed: None,
            page: None,
        }];
        let mut elements = Vec::new();
        while let Some(PendingElement {
            value,
            listed,
            page,
        }) = pending.pop()
        {
            let object = match value {
                ObjectVariant::Reference(id) => Some(id),
                _ => None,
            };
            if object.is_some_and(|object| !visited.insert(object.number)) {
                continue;
            }
            let Ok(entries) = reader.read::<Dictionary>(&value) else {
                continue;
            };
            let page = Self::reference(&entries, b"Pg").or(page);
            let parent = elements.len();
            let node = StructureNode {
                object: object.unwrap_or(root.object),
                entries,
            };
            let mut kids = Vec::new();
            for (position, kid) in node.kids(&reader).into_iter().enumerate() {
                match self.kind(&kid, page, &reader) {
                    KidKind::Removed => kids.push(None),
                    KidKind::Kept => kids.push(Some(kid)),
                    KidKind::Element => {
                        pending.push(PendingElement {
                            value: kid.clone(),
                            listed: Some(ListedKid { parent, position }),
                            page,
                        });
                        kids.push(Some(kid));
                    }
                }
            }
            elements.push(PrunedElement {
                listed,
                object,
                entries: node.entries,
                is_changed: kids.iter().any(Option::is_none),
                kids,
            });
        }
        drop(reader);
        self.elements = elements;
    }

    /// What `kid` of an element is, whose content is on `page` unless it names another one.
    fn kind(
        &self,
        kid: &ObjectVariant,
        page: Option<ObjectId>,
        reader: &ObjectReader<EditedObjects<'_>>,
    ) -> KidKind {
        let is_removed =
            |object: Option<ObjectId>| object.is_some_and(|id| self.removed.contains(&id.number));
        let content = |is_removed| {
            if is_removed {
                KidKind::Removed
            } else {
                KidKind::Kept
            }
        };
        if let ObjectVariant::Integer(_) = kid {
            return content(is_removed(page));
        }
        let Ok(entries) = reader.read::<Dictionary>(kid) else {
            return KidKind::Kept;
        };
        let page = Self::reference(&entries, b"Pg").or(page);
        let kind: Option<PdfName> = reader.lenient(&entries, b"Type");
        match kind.as_ref().map(PdfName::as_bytes) {
            Some(b"MCR") => content(is_removed(page)),
            Some(b"OBJR") => {
                content(is_removed(page) || is_removed(Self::reference(&entries, b"Obj")))
            }
            _ => KidKind::Element,
        }
    }

    /// The object that the entry `key` of `entries` refers to.
    fn reference(entries: &Dictionary, key: &[u8]) -> Option<ObjectId> {
        match entries.get(key) {
            Some(ObjectVariant::Reference(id)) => Some(*id),
            _ => None,
        }
    }

    /// Removes the elements left without content, and writes those that keep some. Returns the
    /// entries of the root, or `None` when nothing changed.
    fn remove_elements(&mut self) -> Option<Dictionary> {
        // From the last, so that what is below an element is known before it is reached.
        while let Some(element) = self.elements.pop() {
            let PrunedElement {
                listed,
                object,
                mut entries,
                kids,
                is_changed,
            } = element;
            let was_empty = kids.is_empty();
            let kept: PdfArray = kids.into_iter().flatten().collect();
            let page = Self::reference(&entries, b"Pg");
            let lost_page = page.is_some_and(|page| self.removed.contains(&page.number));
            let is_gone = kept.is_empty() && (is_changed || (was_empty && lost_page));
            if is_changed {
                entries.insert(b"K", ObjectVariant::Array(kept));
            }
            if lost_page {
                entries.take(b"Pg");
            }
            let Some(listed) = listed else {
                return is_changed.then_some(entries);
            };
            let entries = if is_gone {
                ObjectVariant::Null
            } else {
                ObjectVariant::Dictionary(entries)
            };
            if !is_gone && !is_changed && !lost_page {
                continue;
            }
            if let Some(object) = object {
                let objects = &mut self.document.assets.objects;
                objects.replace(object, entries.clone());
            }
            let Some(parent) = self.elements.get_mut(listed.parent) else {
                continue;
            };
            if let Some(kid) = parent.kids.get_mut(listed.position)
                && (is_gone || object.is_none())
            {
                *kid = (!is_gone).then_some(entries);
                parent.is_changed = true;
            }
        }
        None
    }
}
