//! Writing of structure elements.

use pdf_object_reader::{
    dictionary::Dictionary, object_id::ObjectId, object_variant::ObjectVariant, pdf_name::PdfName,
};

use crate::{
    dictionary_encoder::DictionaryEncoder,
    error::{WriteError, WriteResult},
    name_tree::NameTree,
    object_ref::ObjectRef,
    object_store::ObjectStore,
    page::Page,
    parent_tree::{ParentTree, StructureParents},
    save_options::PdfVersion,
    structure_role::{ListNumbering, StructureRole},
    structure_tree::{CellSpan, StructureContent, StructureElement, StructureTree},
    to_pdf_object::{ByteString, TextString, ToPdfObject},
};

/// The namespace of the structure types PDF 2.0 defines.
const PDF_2_0_NAMESPACE: &[u8] = b"http://iso.org/pdf2/ssn";

/// The structure types of a document that PDF 1.7 does not define, with those they are
/// treated as.
#[derive(Debug, Default)]
pub(crate) struct RoleMap {
    /// The names of the standard types, by the name of the document's own.
    pub(crate) entries: Dictionary,
}

impl RoleMap {
    /// Maps `role`, unless it is a standard type.
    ///
    /// # Errors
    /// Fails when its name is already mapped to another type.
    fn add(&mut self, role: &StructureRole) -> WriteResult<()> {
        let mut role = role;
        while let Some(standard) = role.mapped_to() {
            let name = role.name(PdfVersion::V1_7)?;
            let target = ObjectVariant::name_from_bytes(&standard.name(PdfVersion::V1_7)?);
            match self.entries.get(&name) {
                // The document may map types it shares with a later version in its own way.
                Some(known) if *known != target && matches!(role, StructureRole::Custom { .. }) => {
                    return Err(WriteError::RoleMappedTwice(PdfName::from_bytes(&*name)));
                }
                Some(_) => {}
                None => {
                    self.entries.insert(&*name, target);
                }
            }
            role = standard;
        }
        Ok(())
    }
}

/// A structure tree whose elements have been written.
pub(crate) struct WrittenStructure {
    /// The objects of the elements, indexed by the identity of each.
    pub(crate) elements: Vec<ObjectId>,
    /// References to the top-level elements.
    pub(crate) top_level: Vec<ObjectVariant>,
}

/// The logical structure of a new document.
pub(crate) struct WrittenTree {
    /// The root.
    pub(crate) root: ObjectRef<StructureTree>,
    /// The objects of the elements, indexed by the identity of each.
    pub(crate) elements: Vec<ObjectId>,
}

/// Writes structure elements.
pub(crate) struct StructureWriter<'a> {
    /// The elements.
    tree: &'a StructureTree,
    /// The version whose structure types are used.
    version: PdfVersion,
    /// The types of the document's own.
    pub(crate) roles: RoleMap,
    /// The elements that have an identifier.
    pub(crate) identifiers: NameTree<StructureElement>,
}

impl<'a> StructureWriter<'a> {
    /// Creates a writer of `tree` in terms of the structure types of `version`.
    pub(crate) fn new(tree: &'a StructureTree, version: PdfVersion) -> Self {
        Self {
            tree,
            version,
            roles: RoleMap::default(),
            identifiers: NameTree::default(),
        }
    }

    /// Writes the elements as the logical structure of a new document. The pages and
    /// annotations it refers to have to be written already, and are given their keys in the
    /// parent tree.
    ///
    /// # Errors
    /// Fails when an element is invalid, or refers to something that was not written.
    pub(crate) fn write(mut self, objects: &mut ObjectStore) -> WriteResult<WrittenTree> {
        let root = objects.allocate()?;
        let namespace = match self.version {
            PdfVersion::V1_7 => None,
            PdfVersion::V2_0 => Some(objects.add(&StandardNamespace)?.id()),
        };
        let document = match self.tree.document_element() {
            Some(_) => None,
            None => Some(objects.allocate()?),
        };
        let WrittenStructure {
            elements,
            top_level,
        } = self.write_elements(document.unwrap_or(root), namespace, objects)?;
        let kids = match document {
            Some(document) => {
                let element = ElementObject {
                    element: &StructureElement::new(StructureRole::Document),
                    version: self.version,
                    namespace,
                    parent: root,
                    identifier: None,
                    kids: top_level,
                };
                objects.fill(ObjectRef::from_id(document), &element)?;
                vec![ObjectVariant::Reference(document)]
            }
            None => top_level,
        };

        let mut parent_tree = ParentTree::default();
        let parents = StructureParents::new(self.tree, &elements);
        for (page, parents) in &parents.pages {
            let key = parent_tree.add(parents.added_to(Vec::new()))?;
            objects.insert_entry(*page, b"StructParents", ObjectVariant::Integer(key))?;
        }
        for (annotation, element) in &parents.annotations {
            let key = parent_tree.add(ObjectVariant::Reference(*element))?;
            objects.insert_entry(*annotation, b"StructParent", ObjectVariant::Integer(key))?;
        }

        let mut dictionary = DictionaryEncoder::new(objects);
        dictionary.name(b"Type", b"StructTreeRoot");
        dictionary.object(b"K", ObjectVariant::Array(kids.into()));
        dictionary.indirect(b"ParentTree", &parent_tree)?;
        dictionary.entry(b"ParentTreeNextKey", &parent_tree.next_key)?;
        if !self.roles.entries.is_empty() {
            dictionary.object(b"RoleMap", ObjectVariant::Dictionary(self.roles.entries));
        }
        if !self.identifiers.is_empty() {
            dictionary.indirect(b"IDTree", &self.identifiers)?;
        }
        if let Some(namespace) = namespace {
            let namespaces = vec![ObjectVariant::Reference(namespace)];
            dictionary.object(b"Namespaces", ObjectVariant::Array(namespaces.into()));
        }
        let dictionary = dictionary.finish();
        objects.replace(root, dictionary);
        Ok(WrittenTree {
            root: ObjectRef::from_id(root),
            elements,
        })
    }

    /// Writes the elements, with the top-level ones below the object `parent`. Those of a
    /// standard type are in the namespace `namespace`.
    ///
    /// # Errors
    /// Fails when an element that is not in the tree was used, or one is invalid.
    pub(crate) fn write_elements(
        &mut self,
        parent: ObjectId,
        namespace: Option<ObjectId>,
        objects: &mut ObjectStore,
    ) -> WriteResult<WrittenStructure> {
        self.tree.check_elements()?;
        let elements = self
            .tree
            .elements()
            .iter()
            .map(|_| objects.allocate())
            .collect::<WriteResult<Vec<_>>>()?;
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

        for ((element, object), parent) in self.tree.elements().iter().zip(&elements).zip(parents) {
            let is_custom = matches!(element.role, StructureRole::Custom { .. });
            let namespace = namespace.filter(|_| !is_custom);
            if namespace.is_none() {
                self.roles.add(&element.role)?;
            }
            let reference = ObjectRef::from_id(*object);
            let identifier = match element.role.standard() {
                StructureRole::Note => Some(self.identify(reference)),
                _ => None,
            };
            let element = ElementObject {
                element,
                version: self.version,
                namespace,
                parent,
                identifier,
                kids: ElementContent {
                    element,
                    objects: &elements,
                }
                .kids(),
            };
            objects.fill(ObjectRef::from_id(*object), &element)?;
        }
        let top_level = self
            .tree
            .roots()
            .iter()
            .filter_map(|root| root.select(&elements))
            .map(|root| ObjectVariant::Reference(*root))
            .collect();
        Ok(WrittenStructure {
            elements,
            top_level,
        })
    }

    /// Gives `element` an identifier no other element has.
    fn identify(&mut self, element: ObjectRef<StructureElement>) -> Vec<u8> {
        let mut number = u64::from(element.id().number);
        let identifier = loop {
            let identifier = format!("note-{number}").into_bytes();
            if !self.identifiers.entries.contains_key(&identifier) {
                break identifier;
            }
            number = number.saturating_add(1);
        };
        self.identifiers.entries.insert(identifier.clone(), element);
        identifier
    }
}

/// The namespace of the types PDF 2.0 defines, as an object.
struct StandardNamespace;

impl ToPdfObject for StandardNamespace {
    fn to_pdf_object(&self, objects: &mut ObjectStore) -> WriteResult<ObjectVariant> {
        let mut dictionary = DictionaryEncoder::new(objects);
        dictionary.name(b"Type", b"Namespace");
        dictionary.entry(b"NS", &ByteString(PDF_2_0_NAMESPACE))?;
        Ok(dictionary.finish())
    }
}

/// The content of an element, with the objects of all elements.
struct ElementContent<'a> {
    /// The element.
    element: &'a StructureElement,
    /// The objects, indexed by the identity of each element.
    objects: &'a [ObjectId],
}

impl ElementContent<'_> {
    /// The content as the element's dictionary lists it.
    fn kids(&self) -> Vec<ObjectVariant> {
        let own_page = self.element.page();
        self.element
            .content()
            .iter()
            .filter_map(|content| {
                let mut dictionary = Dictionary::default();
                if let Some(page) = content.page()
                    && own_page != Some(page)
                {
                    dictionary.insert(b"Pg", ObjectVariant::Reference(page.id()));
                }
                match content {
                    StructureContent::Element(child) => {
                        return child
                            .select(self.objects)
                            .map(|child| ObjectVariant::Reference(*child));
                    }
                    StructureContent::Marked(marked) => {
                        let identifier = ObjectVariant::Integer(i64::from(marked.identifier));
                        if dictionary.is_empty() {
                            return Some(identifier);
                        }
                        dictionary.insert(b"Type", ObjectVariant::name_from_bytes(b"MCR"));
                        dictionary.insert(b"MCID", identifier);
                    }
                    StructureContent::Annotation { annotation, .. } => {
                        dictionary.insert(b"Type", ObjectVariant::name_from_bytes(b"OBJR"));
                        dictionary.insert(b"Obj", ObjectVariant::Reference(annotation.id()));
                    }
                }
                Some(ObjectVariant::Dictionary(dictionary))
            })
            .collect()
    }
}

impl StructureElement {
    /// The page of the element's first content, which the element states for all of it.
    fn page(&self) -> Option<ObjectRef<Page>> {
        self.content().iter().find_map(StructureContent::page)
    }
}

/// An element with the objects it is connected to.
struct ElementObject<'a> {
    /// The element.
    element: &'a StructureElement,
    /// The version whose structure types are used.
    version: PdfVersion,
    /// The namespace of its type, unless that is the one of PDF 1.7.
    namespace: Option<ObjectId>,
    /// The element above, or the root.
    parent: ObjectId,
    /// The identifier.
    identifier: Option<Vec<u8>>,
    /// The content.
    kids: Vec<ObjectVariant>,
}

impl ToPdfObject for ElementObject<'_> {
    fn to_pdf_object(&self, objects: &mut ObjectStore) -> WriteResult<ObjectVariant> {
        let element = self.element;
        let mut dictionary = DictionaryEncoder::new(objects);
        dictionary.name(b"Type", b"StructElem");
        dictionary.name(b"S", &element.role.name(self.version)?);
        dictionary.object(b"P", ObjectVariant::Reference(self.parent));
        if let Some(namespace) = self.namespace {
            dictionary.object(b"NS", ObjectVariant::Reference(namespace));
        }
        dictionary.optional(b"Pg", element.page().as_ref())?;
        if !self.kids.is_empty() {
            dictionary.object(b"K", ObjectVariant::Array(self.kids.clone().into()));
        }
        dictionary.optional_bytes(b"ID", self.identifier.as_deref())?;
        let alternative_text = element.alternative_text.as_deref().map(TextString);
        dictionary.optional(b"Alt", alternative_text.as_ref())?;
        let actual_text = element.actual_text.as_deref().map(TextString);
        dictionary.optional(b"ActualText", actual_text.as_ref())?;
        let language = element.language.as_deref().map(TextString);
        dictionary.optional(b"Lang", language.as_ref())?;
        if let Some(attributes) = element.attributes()? {
            dictionary.object(b"A", ObjectVariant::Dictionary(attributes));
        }
        Ok(dictionary.finish())
    }
}

impl StructureElement {
    /// The attributes that say more about the element than its type does.
    ///
    /// # Errors
    /// Fails when a cell covers more rows or columns than PDF has numbers for.
    fn attributes(&self) -> WriteResult<Option<Dictionary>> {
        let name = ObjectVariant::name_from_bytes;
        let role = self.role.standard();
        let mut attributes = Dictionary::default();
        match role {
            StructureRole::List(numbering) if *numbering != ListNumbering::None => {
                attributes.insert(b"ListNumbering", name(numbering.pdf_name()));
            }
            StructureRole::TableHeader(scope) => {
                attributes.insert(b"Scope", name(scope.pdf_name()));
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
