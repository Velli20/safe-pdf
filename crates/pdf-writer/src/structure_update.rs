//! Writing of changed structure elements of an existing document.

use std::collections::BTreeSet;

use pdf_document_edit::name_tree::NameTree;
use pdf_object_reader::{
    dictionary::Dictionary, object_id::ObjectId, object_variant::ObjectVariant, pdf_array::PdfArray,
};
use pdf_object_writer::{
    ByteString, DictionaryEncoder, ObjectRef, ObjectStore, ObjectWriteResult, PdfVersion,
    TextString,
};
use pdf_structure::{DocumentStructure, StructureElement, StructureElementId, StructureRole};

use crate::{
    edited_document::EditedDocument,
    edited_structure::ADDED_TYPES,
    error::WriteResult,
    parent_tree::{ParentTree, StructureParents, TaggedOwner},
    role_map::RoleMap,
    structure_root::{StructureNode, StructureRoot},
    structure_writer::{ElementContent, ElementObject, EncodedAttributes},
};

/// The attributes of lists that [`StructureElement`] has fields for.
const LIST_ATTRIBUTES: [&[u8]; 1] = [b"ListNumbering"];
/// The attributes of tables that [`StructureElement`] has fields for.
const TABLE_ATTRIBUTES: [&[u8]; 3] = [b"Scope", b"ColSpan", b"RowSpan"];

/// The difference between the structure a document has and the one it is to have.
///
/// Only elements that differ are written, and keep the entries that the model of them lacks.
pub(crate) struct StructureUpdate<'a> {
    /// The structure of the document.
    before: &'a DocumentStructure,
    /// The same structure with changes.
    after: &'a DocumentStructure,
    /// The element that each is in, by its identity. `None` at the top level, and for elements
    /// that are not in the tree any more.
    parents: Vec<Option<StructureElementId>>,
    /// The object of each element, by its identity.
    objects: Vec<ObjectId>,
}

/// An element that differs.
struct ChangedElement<'a> {
    /// What the document has, if the element is an object of its own there.
    before: Option<StoredElement<'a>>,
    /// The element.
    after: &'a StructureElement,
    /// The object that holds it.
    object: ObjectId,
    /// The object that it is in.
    parent: ObjectId,
    /// What it lists.
    content: ElementContent<'a>,
    /// Whether its content has to be listed again.
    is_relisted: bool,
}

/// An element as the document has it.
struct StoredElement<'a> {
    /// The element.
    element: &'a StructureElement,
    /// Its entries.
    entries: Dictionary,
    /// Its attributes, without revision numbers.
    attributes: Vec<ObjectVariant>,
}

impl<'a> StructureUpdate<'a> {
    /// Compares `after`, a changed copy of `before`, with it.
    pub(crate) fn new(before: &'a DocumentStructure, after: &'a DocumentStructure) -> Self {
        let tree = &after.tree;
        let mut parents = vec![None; tree.elements().len()];
        for id in tree.reading_order() {
            let content = tree.element(id).map(StructureElement::content);
            for child in content.unwrap_or_default().iter() {
                if let Some(parent) = child
                    .element()
                    .and_then(|child| child.select_mut(&mut parents))
                {
                    *parent = Some(id);
                }
            }
        }
        Self {
            before,
            after,
            parents,
            objects: Vec::new(),
        }
    }

    /// Writes what differs into `document`.
    ///
    /// # Errors
    /// Fails when an element is invalid, or no object numbers are left.
    pub(crate) fn write(mut self, document: &mut EditedDocument) -> WriteResult<()> {
        self.write_declarations(document)?;
        let (before, after) = (&self.before.tree, &self.after.tree);
        after.check_elements()?;
        if before.elements() == after.elements() && before.roots() == after.roots() {
            return Ok(());
        }
        let Some(node) = document.structure_node()? else {
            return document.add_structure(after);
        };
        self.objects = after
            .ids()
            .map(|id| match self.stored_object(id) {
                Some(object) => Ok(object),
                None => document.assets.objects.allocate(),
            })
            .collect::<ObjectWriteResult<_>>()?;

        let mut root = self.root(node, document)?;
        self.write_elements(&mut root, document)?;
        let owners = self.changed_owners();
        root.parents.extend(
            &StructureParents::collect(&owners),
            &mut document.assets.objects,
        )?;
        let root = root.finish(&mut document.assets.objects)?;
        document.edit_catalog(|catalog| {
            catalog.insert(b"StructTreeRoot", ObjectVariant::Reference(root.id()));
        })
    }

    /// Writes the language and whether the document is tagged into the catalog.
    fn write_declarations(&self, document: &mut EditedDocument) -> WriteResult<()> {
        if self.before.language != self.after.language {
            let language = self.after.language.as_deref().map(TextString);
            let objects = &mut document.assets.objects;
            let mut entries = DictionaryEncoder::new(objects);
            entries.optional(b"Lang", language)?;
            let language = entries.into_dictionary().take(b"Lang");
            document.edit_catalog(|catalog| {
                catalog.take(b"Lang");
                if let Some(language) = language {
                    catalog.insert(b"Lang", language);
                }
            })?;
        }
        if self.before.is_marked != self.after.is_marked {
            let catalog = document.catalog()?;
            let known: Option<Dictionary> = document.reader().lenient(&catalog, b"MarkInfo");
            let mut entries = known.unwrap_or_default();
            entries.insert(b"Marked", ObjectVariant::Boolean(self.after.is_marked));
            document.edit_catalog(|catalog| {
                catalog.insert(b"MarkInfo", ObjectVariant::Dictionary(entries));
            })?;
        }
        Ok(())
    }

    /// The object that the document has for the element `id`.
    fn stored_object(&self, id: StructureElementId) -> Option<ObjectId> {
        self.before.source(id)?.object
    }

    /// The object of the element `id`.
    fn object(&self, id: StructureElementId) -> Option<ObjectId> {
        id.select(&self.objects).copied()
    }

    /// The root `node` with the top-level elements the document is to have, and the objects that
    /// change elements collected in `document`.
    fn root(
        &self,
        node: StructureNode,
        document: &mut EditedDocument,
    ) -> WriteResult<StructureRoot> {
        let owners = self.changed_owners();
        let changed: BTreeSet<_> = owners.iter().map(TaggedOwner::container).collect();
        let reader = document.reader();
        let mut identifiers: NameTree<StructureElement> =
            NameTree::read(node.entries.get(b"IDTree"), &reader);
        let present: BTreeSet<_> = self
            .after
            .tree
            .reading_order()
            .filter_map(|id| self.object(id))
            .collect();
        let known = self.before.tree.ids();
        let gone: BTreeSet<_> = known
            .filter_map(|id| self.object(id))
            .filter(|object| !present.contains(object))
            .collect();
        identifiers
            .entries
            .retain(|_, element| !gone.contains(&element.id()));
        let parents = ParentTree::read(&node.entries, changed.iter().copied(), &reader);
        let roles = RoleMap {
            entries: reader
                .lenient(&node.entries, b"RoleMap")
                .unwrap_or_default(),
        };
        drop(reader);
        for object in changed.iter().filter(|object| !parents.knows(**object)) {
            document.edit_dictionary(*object, |_| {})?;
        }
        let kids = self.after.tree.roots().iter();
        let kids = kids.filter_map(|id| self.object(*id).map(ObjectVariant::Reference));
        Ok(StructureRoot {
            kids: kids.collect(),
            document: None,
            version: ADDED_TYPES,
            namespace: None,
            roles,
            identifiers,
            parents,
            node,
        })
    }

    /// The content that belongs to another element than in the document.
    fn changed_owners(&self) -> Vec<TaggedOwner> {
        let known: BTreeSet<_> = self.before.tree.ids().collect();
        let mut owners = Vec::new();
        for id in self.after.tree.reading_order() {
            let (Ok(element), Some(object)) = (self.after.tree.element(id), self.object(id)) else {
                continue;
            };
            let stored = if known.contains(&id) && self.stored_object(id).is_some() {
                self.before.element(id)
            } else {
                None
            };
            let stored = stored.map_or(&[][..], StructureElement::content);
            let content = element.content().iter();
            let changed =
                content.filter(|content| content.element().is_none() && !stored.contains(content));
            owners.extend(changed.map(|content| TaggedOwner {
                content: *content,
                element: object,
            }));
        }
        owners
    }

    /// Writes the elements that differ below `root`.
    fn write_elements(
        &self,
        root: &mut StructureRoot,
        document: &mut EditedDocument,
    ) -> WriteResult<()> {
        // The elements whose content takes the page from an element that states another one now.
        let mut repaged = BTreeSet::new();
        for id in self.after.tree.reading_order() {
            let after = self.after.tree.element(id)?;
            let Some(object) = self.object(id) else {
                continue;
            };
            let parent = id.select(&self.parents).copied().flatten();
            let before = self.stored(id, document);
            let content = ElementContent {
                element: after,
                objects: &self.objects,
            };
            let old_parent = self.before.source(id).and_then(|source| source.parent);
            let is_moved = before.is_some() && old_parent != parent;
            let states_page = before
                .as_ref()
                .is_some_and(|before| before.entries.get(b"Pg").is_some());
            let loses_page = !states_page
                && (is_moved || parent.is_some_and(|parent| repaged.contains(&parent)));
            let has_new_object = after.content().iter().any(|content| {
                let child = content.element();
                child.is_some_and(|child| self.stored_object(child).is_none())
            });
            let is_relisted = before.as_ref().is_none_or(|before| {
                has_new_object || loses_page || before.element.content() != after.content()
            });
            let old_page = before
                .as_ref()
                .and_then(|before| before.entries.reference(b"Pg"));
            if loses_page || (is_relisted && old_page != content.page()) {
                repaged.insert(id);
            }
            let is_same = before
                .as_ref()
                .is_some_and(|before| before.element == after);
            if is_same && !is_relisted && !is_moved {
                continue;
            }
            let parent = parent.and_then(|parent| self.object(parent));
            ChangedElement {
                before,
                after,
                object,
                parent: parent.unwrap_or(root.node.object),
                content,
                is_relisted,
            }
            .write(root, &mut document.assets.objects)?;
        }
        Ok(())
    }

    /// The element `id` as `document` has it, if it is an object of its own there.
    fn stored(
        &self,
        id: StructureElementId,
        document: &EditedDocument,
    ) -> Option<StoredElement<'a>> {
        let object = self.stored_object(id)?;
        let reader = document.reader();
        let entries: Dictionary = reader.read_indirect(object).ok()?;
        let listed: Option<PdfArray> = reader.lenient(&entries, b"A");
        let listed = match (listed, entries.get(b"A")) {
            (Some(listed), _) => listed.into_iter().collect(),
            (None, single) => single.into_iter().cloned().collect::<Vec<_>>(),
        };
        let attributes = listed.into_iter().filter_map(|listed| {
            let entries: Dictionary = reader.read(&listed).ok()?;
            Some(ObjectVariant::Dictionary(entries))
        });
        Some(StoredElement {
            element: self.before.element(id)?,
            attributes: attributes.collect(),
            entries,
        })
    }
}

impl ChangedElement<'_> {
    /// Writes the element into `objects`, and its type and identifier into `root`.
    ///
    /// # Errors
    /// Fails when the element is invalid.
    fn write(mut self, root: &mut StructureRoot, objects: &mut ObjectStore) -> WriteResult<()> {
        let is_known = self
            .before
            .as_ref()
            .is_some_and(|before| before.element.role == self.after.role);
        if !is_known {
            root.roles.add(&self.after.role)?;
        }
        let has_identifier = self
            .before
            .as_ref()
            .is_some_and(|before| before.entries.get(b"ID").is_some());
        let needs_identifier =
            *self.after.role.standard() == StructureRole::Note && !has_identifier;
        let identifier = needs_identifier.then(|| root.identify(ObjectRef::from_id(self.object)));
        match self.before.take() {
            Some(before) => self.patch(before, identifier, objects),
            None => {
                let element = ElementObject {
                    element: self.after,
                    version: PdfVersion::V1_7,
                    namespace: None,
                    parent: self.parent,
                    identifier,
                    page: self.content.page(),
                    kids: self.content.kids(),
                };
                Ok(objects.define(self.object, &element)?)
            }
        }
    }

    /// Changes the entries of `before` that differ.
    fn patch(
        &self,
        before: StoredElement<'_>,
        identifier: Option<Vec<u8>>,
        objects: &mut ObjectStore,
    ) -> WriteResult<()> {
        let StoredElement {
            element: old,
            entries,
            attributes,
        } = before;
        let new = self.after;
        let mut entries = DictionaryEncoder::extending(entries, objects);
        entries.entry(b"P", &self.parent)?;
        if old.role != new.role {
            entries.name(b"S", &new.role.name(ADDED_TYPES)?);
            entries.replace(b"NS", None::<ObjectId>)?;
        }
        if let Some(identifier) = &identifier {
            entries.entry(b"ID", &ByteString(identifier.as_slice()))?;
        }
        for TextEntry { key, old, new } in [
            TextEntry::new(b"Alt", &old.alternative_text, &new.alternative_text),
            TextEntry::new(b"ActualText", &old.actual_text, &new.actual_text),
            TextEntry::new(b"E", &old.expansion, &new.expansion),
            TextEntry::new(b"Lang", &old.language, &new.language),
        ] {
            if old != new {
                entries.replace(key, new.map(TextString))?;
            }
        }
        if self.is_relisted {
            entries.replace(b"Pg", self.content.page())?;
            let kids = self.content.kids();
            entries.object(b"K", ObjectVariant::Array(kids.into()));
        }
        let mut entries = entries.into_dictionary();
        if old.role != new.role || old.cell_span != new.cell_span {
            entries.take(b"A");
            if let Some(attributes) = self.attributes(attributes)? {
                entries.insert(b"A", attributes);
            }
        }
        objects.replace(self.object, ObjectVariant::Dictionary(entries));
        Ok(())
    }

    /// The attributes of the element, with those in `stored` that the model of it lacks.
    fn attributes(&self, stored: Vec<ObjectVariant>) -> WriteResult<Option<ObjectVariant>> {
        let mut kept: Vec<_> = stored.into_iter().filter_map(Self::without_known).collect();
        let new = self.after.attribute_dictionary()?;
        kept.extend(new.map(ObjectVariant::Dictionary));
        Ok(match kept.as_slice() {
            [] => None,
            [only] => Some(only.clone()),
            _ => Some(ObjectVariant::Array(PdfArray::from(kept))),
        })
    }

    /// `attributes` without those that are written anew; `None` when nothing is left.
    fn without_known(attributes: ObjectVariant) -> Option<ObjectVariant> {
        let ObjectVariant::Dictionary(mut entries) = attributes else {
            return None;
        };
        for key in LIST_ATTRIBUTES.iter().chain(&TABLE_ATTRIBUTES) {
            entries.take(key);
        }
        let is_empty = entries.keys().all(|key| key == b"O");
        (!is_empty).then_some(ObjectVariant::Dictionary(entries))
    }
}

/// A text that an element states, before and after.
struct TextEntry<'a> {
    /// The key.
    key: &'static [u8],
    /// The text before.
    old: Option<&'a str>,
    /// The text after.
    new: Option<&'a str>,
}

impl<'a> TextEntry<'a> {
    /// Compares `old` with `new`.
    fn new(key: &'static [u8], old: &'a Option<String>, new: &'a Option<String>) -> Self {
        Self {
            key,
            old: old.as_deref(),
            new: new.as_deref(),
        }
    }
}
