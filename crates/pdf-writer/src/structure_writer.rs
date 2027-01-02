//! Writing of structure elements.

use pdf_object_reader::{
    dictionary::Dictionary, object_id::ObjectId, object_variant::ObjectVariant,
};
use pdf_object_writer::{
    ByteString, DictionaryEncoder, ObjectRef, ObjectStore, ObjectWriteResult, PdfVersion,
    TextString, ToPdfObject,
};
use pdf_structure::{
    CellSpan, ListNumbering, StructureContent, StructureElement, StructureRole, StructureTree,
};

use crate::{
    error::{WriteError, WriteResult},
    structure_root::StructureRoot,
};

/// Writes structure elements below a root.
pub(crate) struct StructureWriter<'a> {
    /// The elements.
    pub(crate) tree: &'a StructureTree,
    /// The root, which records the types and identifiers of the elements.
    pub(crate) root: &'a mut StructureRoot,
}

impl StructureWriter<'_> {
    /// Writes the elements, with the top-level ones below the object `parent`, and returns
    /// their objects, indexed by the identity of each.
    ///
    /// # Errors
    /// Fails when an element that is not in the tree was used, or one is invalid.
    pub(crate) fn write(
        self,
        parent: ObjectId,
        objects: &mut ObjectStore,
    ) -> WriteResult<Vec<ObjectId>> {
        self.tree.check_elements()?;
        let elements = self
            .tree
            .elements()
            .iter()
            .map(|_| objects.allocate())
            .collect::<ObjectWriteResult<Vec<_>>>()?;
        let mut parents = vec![parent; elements.len()];
        for (element, object) in self.tree.elements().iter().zip(&elements) {
            for content in element.content() {
                if let StructureContent::Element(child) = content
                    && let Some(parent) = child.select_mut(&mut parents)
                {
                    *parent = *object;
                }
            }
        }

        for id in self.tree.reading_order() {
            let element = self.tree.element(id)?;
            let (Some(object), Some(parent)) = (id.select(&elements), id.select(&parents)) else {
                continue;
            };
            let is_custom = matches!(element.role, StructureRole::Custom { .. });
            let namespace = self.root.namespace.filter(|_| !is_custom);
            if namespace.is_none() {
                self.root.roles.add(&element.role)?;
            }
            let identifier = match element.role.standard() {
                StructureRole::Note => Some(self.root.identify(ObjectRef::from_id(*object))),
                _ => None,
            };
            let content = ElementContent {
                element,
                objects: &elements,
            };
            let element = ElementObject {
                element,
                version: self.root.version,
                namespace,
                parent: *parent,
                identifier,
                page: content.page(),
                kids: content.kids(),
            };
            objects.define(*object, &element)?;
        }
        Ok(elements)
    }
}

/// The content of an element, with the objects of all elements.
pub(crate) struct ElementContent<'a> {
    /// The element.
    pub(crate) element: &'a StructureElement,
    /// The objects, indexed by the identity of each element.
    pub(crate) objects: &'a [ObjectId],
}

impl ElementContent<'_> {
    /// The page of the first content, which the element states for all of it.
    pub(crate) fn page(&self) -> Option<ObjectId> {
        let content = self.element.content();
        content.iter().find_map(StructureContent::page)
    }

    /// The content as the element's dictionary lists it.
    pub(crate) fn kids(&self) -> Vec<ObjectVariant> {
        let own_page = self.page();
        self.element
            .content()
            .iter()
            .filter_map(|content| {
                let mut dictionary = Dictionary::default();
                if let Some(page) = content.page()
                    && own_page != Some(page)
                {
                    dictionary.insert(b"Pg", ObjectVariant::Reference(page));
                }
                match content {
                    StructureContent::Element(child) => {
                        return child
                            .select(self.objects)
                            .map(|child| ObjectVariant::Reference(*child));
                    }
                    StructureContent::Marked(marked) => {
                        if let Some(form) = marked.form {
                            dictionary.insert(b"Stm", ObjectVariant::Reference(form));
                        }
                        let identifier = ObjectVariant::Integer(i64::from(marked.identifier));
                        if dictionary.is_empty() {
                            return Some(identifier);
                        }
                        dictionary.insert(b"Type", ObjectVariant::name_from_bytes(b"MCR"));
                        dictionary.insert(b"MCID", identifier);
                    }
                    StructureContent::Annotation {
                        annotation: object, ..
                    }
                    | StructureContent::ExternalObject { object, .. } => {
                        dictionary.insert(b"Type", ObjectVariant::name_from_bytes(b"OBJR"));
                        dictionary.insert(b"Obj", ObjectVariant::Reference(*object));
                    }
                }
                Some(ObjectVariant::Dictionary(dictionary))
            })
            .collect()
    }
}

/// An element with the objects it is connected to.
pub(crate) struct ElementObject<'a> {
    /// The element.
    pub(crate) element: &'a StructureElement,
    /// The version whose structure types are used.
    pub(crate) version: PdfVersion,
    /// The namespace of its type, unless that is the one of PDF 1.7.
    pub(crate) namespace: Option<ObjectId>,
    /// The element above, or the root.
    pub(crate) parent: ObjectId,
    /// The identifier.
    pub(crate) identifier: Option<Vec<u8>>,
    /// The page of its first content.
    pub(crate) page: Option<ObjectId>,
    /// The content.
    pub(crate) kids: Vec<ObjectVariant>,
}

impl ToPdfObject for ElementObject<'_> {
    fn to_pdf_object(&self, objects: &mut ObjectStore) -> ObjectWriteResult<ObjectVariant> {
        let element = self.element;
        let mut dictionary = DictionaryEncoder::new(objects);
        dictionary.name(b"Type", b"StructElem");
        let role = element.role.name(self.version).map_err(WriteError::from)?;
        dictionary.name(b"S", &role);
        dictionary.entry(b"P", &self.parent)?;
        dictionary.optional(b"NS", self.namespace)?;
        dictionary.optional(b"Pg", self.page)?;
        if !self.kids.is_empty() {
            dictionary.object(b"K", ObjectVariant::Array(self.kids.clone().into()));
        }
        dictionary.optional(b"ID", self.identifier.as_deref().map(ByteString))?;
        let alternative_text = element.alternative_text.as_deref();
        dictionary.optional(b"Alt", alternative_text.map(TextString))?;
        let actual_text = element.actual_text.as_deref();
        dictionary.optional(b"ActualText", actual_text.map(TextString))?;
        let expansion = element.expansion.as_deref();
        dictionary.optional(b"E", expansion.map(TextString))?;
        dictionary.optional(b"Lang", element.language.as_deref().map(TextString))?;
        if let Some(attributes) = element.attribute_dictionary()? {
            dictionary.object(b"A", ObjectVariant::Dictionary(attributes));
        }
        Ok(dictionary.finish())
    }
}

/// Encodes the attributes of structure elements.
pub(crate) trait EncodedAttributes {
    /// The attributes that say more about the element than its type does.
    ///
    /// # Errors
    /// Fails when a cell covers more rows or columns than PDF has numbers for.
    fn attribute_dictionary(&self) -> WriteResult<Option<Dictionary>>;
}

impl EncodedAttributes for StructureElement {
    fn attribute_dictionary(&self) -> WriteResult<Option<Dictionary>> {
        let name = ObjectVariant::name_from_bytes;
        let role = self.role.standard();
        let mut attributes = Dictionary::default();
        match role {
            StructureRole::List(numbering) if *numbering != ListNumbering::None => {
                attributes.insert(b"ListNumbering", name(numbering.pdf_name()));
            }
            StructureRole::TableHeader(scope) => {
                if let Some(scope) = scope.pdf_name() {
                    attributes.insert(b"Scope", name(scope));
                }
            }
            _ => {}
        }
        if matches!(
            role,
            StructureRole::TableHeader(_) | StructureRole::TableData
        ) {
            let CellSpan { columns, rows } = self.cell_span;
            if columns != 1 {
                attributes.insert(b"ColSpan", ObjectVariant::Integer(columns.try_into()?));
            }
            if rows != 1 {
                attributes.insert(b"RowSpan", ObjectVariant::Integer(rows.try_into()?));
            }
        }
        if attributes.is_empty() {
            return Ok(None);
        }
        let owner = match role {
            StructureRole::List(_) => name(b"List"),
            _ => name(b"Table"),
        };
        attributes.insert(b"O", owner);
        Ok(Some(attributes))
    }
}
