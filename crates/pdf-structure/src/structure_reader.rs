//! Reading of the logical structure of an existing document.

use std::{
    collections::{BTreeSet, HashMap, HashSet},
    vec,
};

use pdf_object_reader::{
    FromPdfObject, ObjectAccess, ObjectContext, ObjectReader, ObjectSource, ReadResult,
    dictionary::Dictionary, object_id::ObjectId, object_variant::ObjectVariant, pdf_name::PdfName,
};

use crate::{
    document_structure::{DocumentStructure, ElementSource, TaggedContent},
    element_attributes::{AttributeList, ElementAttributes},
    element_entries::{ElementEntries, Kid, KidList},
    marked_content::MarkedContent,
    parent_entries::{ContentKey, ParentEntries},
    role_resolver::RoleResolver,
    structure_tree::{StructureContent, StructureElement, StructureElementId},
};

/// How deep elements are nested at most. Deeper ones are read as if they were in the deepest one
/// allowed, so that a damaged tree cannot make those who follow it nest without limit.
const DEEPEST_ELEMENT: usize = 128;

/// The entries of the catalog that concern the structure.
struct CatalogEntries {
    /// Whether the document declares to be tagged.
    mark_info: Option<MarkInfo>,
    /// The natural language.
    language: Option<String>,
    /// The root of the structure tree.
    root: Option<RootEntries>,
}

/// The entry `/MarkInfo` of a catalog.
struct MarkInfo {
    /// Whether the document follows the conventions of tagged PDF.
    is_marked: bool,
}

/// The entries of the root of a structure tree.
struct RootEntries {
    /// The top-level elements.
    kids: KidList,
    /// The types of the document's own.
    roles: Dictionary,
    /// The attributes of each class.
    classes: Dictionary,
    /// The root of the parent tree.
    parent_tree: Option<ObjectVariant>,
}

impl FromPdfObject for CatalogEntries {
    fn from_pdf_object(context: ObjectContext<'_, impl ObjectAccess + ?Sized>) -> ReadResult<Self> {
        let mut dictionary = context.dictionary()?;
        Ok(Self {
            mark_info: dictionary.lenient(b"MarkInfo"),
            language: dictionary.lenient(b"Lang"),
            root: dictionary.lenient(b"StructTreeRoot"),
        })
    }
}

impl FromPdfObject for MarkInfo {
    fn from_pdf_object(context: ObjectContext<'_, impl ObjectAccess + ?Sized>) -> ReadResult<Self> {
        let is_marked = context.dictionary()?.lenient(b"Marked");
        Ok(Self {
            is_marked: is_marked.unwrap_or_default(),
        })
    }
}

impl FromPdfObject for RootEntries {
    fn from_pdf_object(
        mut context: ObjectContext<'_, impl ObjectAccess + ?Sized>,
    ) -> ReadResult<Self> {
        let kids = context.reborrow().decode()?;
        let mut dictionary = context.dictionary()?;
        let parent_tree: Option<Dictionary> = dictionary.lenient(b"ParentTree");
        Ok(Self {
            kids,
            roles: dictionary.lenient(b"RoleMap").unwrap_or_default(),
            classes: dictionary.lenient(b"ClassMap").unwrap_or_default(),
            parent_tree: parent_tree.map(ObjectVariant::Dictionary),
        })
    }
}

/// An element whose content is being read.
struct OpenElement {
    /// The element, or `None` for the root.
    id: Option<StructureElementId>,
    /// The object that holds it.
    object: Option<ObjectId>,
    /// The page of the content that does not state its own.
    page: Option<ObjectId>,
    /// The content that is left to read.
    kids: vec::IntoIter<ObjectVariant>,
}

/// Reads the elements below a root.
struct StructureReader<'a, S> {
    /// The document.
    reader: &'a ObjectReader<S>,
    /// The types of the document's own.
    roles: RoleResolver,
    /// The attributes of each class.
    classes: Dictionary,
    /// The elements of content according to the parent tree.
    parents: ParentEntries,
    /// The numbers of the elements and lists read so far, since a damaged tree can contain itself.
    visited: BTreeSet<u32>,
    /// The elements by the numbers of their objects.
    elements: HashMap<u32, StructureElementId>,
    /// The elements around the current one, and that itself.
    open: Vec<OpenElement>,
    /// What was read so far.
    structure: DocumentStructure,
}

impl DocumentStructure {
    /// Reads the structure of the document with the catalog `catalog` and the pages `pages`. What
    /// is damaged is left out.
    #[must_use]
    pub fn read<S: ObjectSource>(
        catalog: &Dictionary,
        pages: &[ObjectId],
        reader: &ObjectReader<S>,
    ) -> Self {
        let catalog = ObjectVariant::Dictionary(catalog.clone());
        let Ok(CatalogEntries {
            mark_info,
            language,
            root,
        }) = reader.read(&catalog)
        else {
            return Self::default();
        };
        let structure = Self {
            is_marked: mark_info.is_some_and(|info| info.is_marked),
            language,
            ..Self::default()
        };
        let Some(root) = root else {
            return structure;
        };
        StructureReader {
            reader,
            roles: RoleResolver { roles: root.roles },
            classes: root.classes,
            parents: ParentEntries::read(root.parent_tree.as_ref(), pages, reader),
            visited: BTreeSet::new(),
            elements: HashMap::new(),
            open: Vec::new(),
            structure,
        }
        .read(root.kids)
    }
}

impl<S: ObjectSource> StructureReader<'_, S> {
    /// Reads the elements among `kids` and all that is in them.
    fn read(mut self, kids: KidList) -> DocumentStructure {
        self.open_element(None, None, None, kids);
        while let Some(open) = self.open.last_mut() {
            let Some(kid) = open.kids.next() else {
                self.open.pop();
                continue;
            };
            self.read_kid(&kid);
        }
        self.add_unlisted_content();
        self.add_form_content();
        self.structure
    }

    /// Continues with `kids`, the content of the element `id`, which `object` holds. A list that
    /// was read before is not read again.
    fn open_element(
        &mut self,
        id: Option<StructureElementId>,
        object: Option<ObjectId>,
        page: Option<ObjectId>,
        kids: KidList,
    ) {
        let list = kids.object.map(|list| list.number);
        if list.is_some_and(|list| !self.visited.insert(list)) {
            return;
        }
        self.open.push(OpenElement {
            id,
            object,
            page,
            kids: kids.kids.into_iter(),
        });
    }

    /// Reads `kid`, the next content of the innermost open element.
    fn read_kid(&mut self, kid: &ObjectVariant) {
        let object = match kid {
            ObjectVariant::Reference(id) => Some(*id),
            _ => None,
        };
        let Ok(decoded) = self.reader.read::<Kid>(kid) else {
            return;
        };
        match decoded {
            Kid::Element => self.read_element(object, kid),
            Kid::Marked {
                page,
                form,
                identifier,
            } => self.read_marked(page, form, identifier),
            Kid::Object {
                page,
                object,
                is_external,
            } => {
                let Some(page) = page.or_else(|| self.current_page()) else {
                    return;
                };
                self.add_content(if is_external {
                    StructureContent::ExternalObject { object, page }
                } else {
                    StructureContent::Annotation {
                        annotation: object,
                        page,
                    }
                });
            }
        }
    }

    /// The page that the innermost open element states.
    fn current_page(&self) -> Option<ObjectId> {
        self.open.last()?.page
    }

    /// Reads marked content of the innermost open element.
    fn read_marked(&mut self, page: Option<ObjectId>, form: Option<ObjectId>, identifier: u32) {
        let page = page.or_else(|| self.current_page());
        let element = self.open.last().and_then(|open| open.object);
        // The parent tree knows the content of pages. That of forms is stated in full.
        let page = match form {
            Some(_) => page,
            None => self.parents.page_of(element, page, identifier),
        };
        if let Some(page) = page {
            self.add_content(StructureContent::Marked(MarkedContent {
                page,
                form,
                identifier,
            }));
        }
    }

    /// Reads the element `kid`, which `object` holds, unless it was read before.
    fn read_element(&mut self, object: Option<ObjectId>, kid: &ObjectVariant) {
        if object.is_some_and(|object| !self.visited.insert(object.number)) {
            return;
        }
        let Ok(entries) = self.reader.read::<ElementEntries>(kid) else {
            return;
        };
        let Some(name) = &entries.role else {
            return;
        };
        let resolved = self
            .roles
            .resolve(name, entries.namespace.as_ref(), self.reader);
        let attributes = self.with_classes(entries.attributes, &entries.classes);
        let mut element = StructureElement::new(attributes.describe(resolved.role));
        element.cell_span = attributes.cell_span();
        element.alternative_text = entries.alternative_text;
        element.actual_text = entries.actual_text;
        element.expansion = entries.expansion;
        element.language = entries.language;

        let parent = self.deepest_parent();
        let id = self.structure.tree.add(parent, element);
        self.structure.sources.push(ElementSource {
            object,
            parent,
            is_unmapped: !resolved.is_mapped,
            lists_headers: attributes.lists_headers,
        });
        if let Some(object) = object {
            self.elements.insert(object.number, id);
        }
        let page = entries.page.or_else(|| self.current_page());
        self.open_element(Some(id), object, page, entries.kids);
    }

    /// The attributes of an element with those of its `classes`.
    fn with_classes(&self, own: ElementAttributes, classes: &[PdfName]) -> ElementAttributes {
        let classes = classes
            .iter()
            .filter_map(|class| self.reader.lenient(&self.classes, class));
        classes.fold(own, |own, AttributeList(class)| own.or(class))
    }

    /// The innermost open element that is not too deep.
    fn deepest_parent(&self) -> Option<StructureElementId> {
        self.open.iter().take(DEEPEST_ELEMENT).next_back()?.id
    }

    /// Adds `content` to the innermost open element, unless that is the root.
    fn add_content(&mut self, content: StructureContent) {
        if let Some(element) = self.open.last().and_then(|open| open.id) {
            self.attach(element, content);
        }
    }

    /// Adds `content` to `element`.
    fn attach(&mut self, element: StructureElementId, content: StructureContent) {
        let Some(page) = content.page() else {
            return;
        };
        self.structure.tree.attach(element, content);
        let contents = self.structure.pages.entry(page).or_default();
        contents.push(TaggedContent { element, content });
    }

    /// Adds the content of pages that only the parent tree lists.
    fn add_unlisted_content(&mut self) {
        let listed: HashSet<_> = self
            .structure
            .pages
            .values()
            .flatten()
            .filter_map(|listed| match listed.content {
                StructureContent::Marked(marked) => Some(ContentKey {
                    container: marked.container(),
                    identifier: marked.identifier,
                }),
                _ => None,
            })
            .collect();
        let unlisted: Vec<_> = self
            .parents
            .iter()
            .filter(|(content, _)| !listed.contains(content))
            .filter_map(|(content, element)| {
                Some(TaggedContent {
                    element: *self.elements.get(&element)?,
                    content: StructureContent::Marked(MarkedContent {
                        page: content.container,
                        form: None,
                        identifier: content.identifier,
                    }),
                })
            })
            .collect();
        for TaggedContent { element, content } in unlisted {
            self.attach(element, content);
        }
    }

    /// Adds the elements of the marked content in form XObjects.
    fn add_form_content(&mut self) {
        for (key, parents) in self.parents.of_forms() {
            let elements = parents.iter().map(|parent| match parent {
                ObjectVariant::Reference(id) => self.elements.get(&id.number).copied(),
                _ => None,
            });
            self.structure.forms.insert(key, elements.collect());
        }
    }
}
