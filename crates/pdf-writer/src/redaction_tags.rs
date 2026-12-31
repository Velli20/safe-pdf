//! Redaction of the logical structure.

use std::collections::{BTreeMap, BTreeSet};

use pdf_document_edit::edited_objects::EditedObjects;
use pdf_object_reader::{
    ObjectAccess, ObjectReader, dictionary::Dictionary, object_id::ObjectId,
    object_kind::ObjectKind, object_variant::ObjectVariant,
};

use crate::{
    edited_document::EditedDocument,
    error::WriteResult,
    redaction_findings::RedactionFindings,
    redaction_report::RedactionProblem,
    redaction_request::ContentTargets,
    redaction_sequences::{MarkedPlace, STATED_TEXTS, stated_texts},
    structure_root::StructureNode,
};

/// A structure element.
#[derive(Debug, Default)]
struct TaggedElement {
    /// The element above it.
    parent: Option<ObjectId>,
    /// The content directly in it.
    places: Vec<MarkedPlace>,
    /// Whether it has a text for what is in it.
    has_text: bool,
    /// Whether that is a text to remove.
    states_removed: bool,
}

/// The structure elements of a document with the content in them.
#[derive(Debug, Default)]
pub(crate) struct TaggedElements {
    /// The elements by their objects.
    elements: BTreeMap<ObjectId, TaggedElement>,
}

/// An element that is still to be read.
struct PendingElement {
    /// Its object.
    object: ObjectId,
    /// The element above it.
    parent: Option<ObjectId>,
    /// The page that its content is on unless it says otherwise.
    page: Option<ObjectId>,
}

impl TaggedElements {
    /// Reads the elements of `document`. Damaged ones are reported to `findings`.
    ///
    /// # Errors
    /// Fails when the catalog cannot be read.
    pub(crate) fn read(
        document: &EditedDocument,
        targets: &ContentTargets<'_>,
        findings: &mut RedactionFindings,
    ) -> WriteResult<Self> {
        let mut tags = Self::default();
        let catalog = document.catalog()?;
        let Some(root) = catalog.reference(b"StructTreeRoot") else {
            if catalog.get(b"StructTreeRoot").is_some() {
                findings.add_problem(RedactionProblem::DamagedTags);
            }
            return Ok(tags);
        };
        let reader = document.reader();
        let mut pending = vec![PendingElement {
            object: root,
            parent: None,
            page: None,
        }];
        while let Some(next) = pending.pop() {
            if tags.elements.contains_key(&next.object) {
                continue;
            }
            let Ok(entries) = reader.read_indirect::<Dictionary>(next.object) else {
                findings.add_problem(RedactionProblem::DamagedTags);
                continue;
            };
            let page = entries.reference(b"Pg").or(next.page);
            let texts = stated_texts(&entries, &reader);
            let mut element = TaggedElement {
                parent: next.parent,
                places: Vec::new(),
                has_text: !texts.is_empty(),
                states_removed: texts.iter().any(|text| targets.is_in(text)),
            };
            let node = StructureNode {
                object: next.object,
                entries,
            };
            for kid in node.kids(&reader) {
                match kid {
                    ObjectVariant::Integer(identifier) => {
                        let place = page.map(|content| MarkedPlace {
                            content,
                            identifier,
                        });
                        element.places.extend(place);
                    }
                    kid => match TaggedKid::read(&kid, page, &reader) {
                        TaggedKid::Content(place) => element.places.push(place),
                        TaggedKid::Element(object) => pending.push(PendingElement {
                            object,
                            parent: Some(node.object),
                            page,
                        }),
                        TaggedKid::Object => {}
                        TaggedKid::Damaged => findings.add_problem(RedactionProblem::DamagedTags),
                    },
                }
            }
            tags.elements.insert(node.object, element);
        }
        Ok(tags)
    }

    /// The content for which an element around it states a text to remove.
    pub(crate) fn stated_places(&self) -> BTreeSet<MarkedPlace> {
        let mut stated = BTreeSet::new();
        for (object, element) in &self.elements {
            let mut around = self.with_ancestors(*object);
            if around.any(|element| element.states_removed) {
                stated.extend(element.places.iter().copied());
            }
        }
        stated
    }

    /// The element `object` and those above it.
    fn with_ancestors(&self, object: ObjectId) -> impl Iterator<Item = &TaggedElement> {
        let above = |element: &&TaggedElement| self.elements.get(&element.parent?);
        std::iter::successors(self.elements.get(&object), above)
    }

    /// Removes the texts that elements state for content from which something was removed.
    ///
    /// # Errors
    /// Fails when an element is not a dictionary.
    pub(crate) fn remove_texts(
        &self,
        document: &mut EditedDocument,
        findings: &mut RedactionFindings,
    ) -> WriteResult<()> {
        let mut described = BTreeSet::new();
        for (object, element) in &self.elements {
            let mut places = element.places.iter();
            if !places.any(|place| findings.touched.contains(place)) {
                continue;
            }
            let mut next = Some(*object);
            while let Some(object) = next.filter(|object| described.insert(*object)) {
                next = self.elements.get(&object).and_then(|above| above.parent);
            }
        }
        for object in described {
            let element = self.elements.get(&object);
            if !element.is_some_and(|element| element.has_text) {
                continue;
            }
            document.edit_dictionary(object, |entries| {
                for key in STATED_TEXTS {
                    entries.take(key);
                }
            })?;
            findings.report.tags = findings.report.tags.saturating_add(1);
        }
        Ok(())
    }
}

/// Something in a structure element, other than a plain identifier.
enum TaggedKid {
    /// Marked content.
    Content(MarkedPlace),
    /// Another element.
    Element(ObjectId),
    /// An annotation or external object.
    Object,
    /// Something else, or content of an unknown page.
    Damaged,
}

impl TaggedKid {
    /// Reads `kid` of an element whose content is on `page`.
    fn read(
        kid: &ObjectVariant,
        page: Option<ObjectId>,
        reader: &ObjectReader<EditedObjects<'_>>,
    ) -> Self {
        let resolved = reader.session().resolve(kid);
        if resolved.is_ok_and(|kid| kid.kind() == ObjectKind::Null) {
            // It was removed.
            return Self::Object;
        }
        let Ok(entries) = reader.read::<Dictionary>(kid) else {
            return Self::Damaged;
        };
        if entries.get(b"S").is_some() {
            return match kid {
                ObjectVariant::Reference(element) => Self::Element(*element),
                _ => Self::Damaged,
            };
        }
        if entries.get(b"Obj").is_some() {
            return Self::Object;
        }
        let content = entries.reference(b"Stm");
        let content = content.or_else(|| entries.reference(b"Pg")).or(page);
        match (content, reader.lenient(&entries, b"MCID")) {
            (Some(content), Some(identifier)) => Self::Content(MarkedPlace {
                content,
                identifier,
            }),
            _ => Self::Damaged,
        }
    }
}
