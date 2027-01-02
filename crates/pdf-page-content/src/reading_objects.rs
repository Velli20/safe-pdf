//! Division of the objects of a page by the structure elements they belong to.

use std::{collections::HashMap, mem};

use pdf_content_stream::ContentStream;
use pdf_document::page::PdfPage;
use pdf_object_reader::object_id::ObjectId;
use pdf_structure::{
    DocumentStructure, MarkedContent, StructureContent, StructureElement, StructureElementId,
    TaggedContent,
};
use pdf_text_engine::FontSystem;

use crate::{
    content_mark::ContentMark,
    content_reader::{ContentReader, FormUse},
    page_object::{PageObject, PageObjectId, PageObjectKind},
    page_reading::TextProperties,
};

/// What one content stream of a page paints, with its marked content.
pub(crate) struct MarkedPart {
    /// The objects in drawing order.
    objects: Vec<PageObject>,
    /// The marked content.
    marks: Vec<ContentMark>,
    /// The form whose content it is, or `None` for that of the page.
    form: Option<FormUse>,
}

impl MarkedPart {
    /// Reads what can be seen of `content`, the parsed content of `page`, and of its forms. A form
    /// comes after the part that paints it.
    pub(crate) fn read_page(
        page: &PdfPage,
        content: Option<&ContentStream>,
        fonts: &FontSystem,
    ) -> Vec<Self> {
        let mut parts = Vec::new();
        ContentReader::new(fonts, None, |part| {
            parts.push(Self {
                objects: part.objects,
                marks: part.marks,
                form: part.form,
            });
        })
        .read_page(page, content);
        parts
    }
}

/// An object of a page or of a form on it.
pub(crate) struct ReadingObject {
    /// Its place among all objects of the page, in drawing order.
    pub(crate) order: usize,
    /// The content of an element that it belongs to.
    pub(crate) owner: Option<TaggedContent>,
    /// The text it stands for, together with others.
    pub(crate) replacement: Option<Replacement>,
    /// What is known about its text.
    pub(crate) properties: TextProperties,
}

/// A text that marked content stands for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Replacement {
    /// The marked content.
    pub(crate) mark: MarkPlace,
    /// The text.
    pub(crate) text: String,
}

/// Which marked content of a page something is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct MarkPlace {
    /// The index of the content stream.
    part: usize,
    /// The operator that begins it.
    operator: usize,
}

/// Objects of a page with what they belong to.
#[derive(Default)]
pub(crate) struct ObjectGroup {
    /// The objects, whose identities are their positions here.
    pub(crate) objects: Vec<PageObject>,
    /// What is known about each.
    pub(crate) details: Vec<ReadingObject>,
}

impl ObjectGroup {
    /// Adds an object.
    fn push(&mut self, object: PageObject, details: ReadingObject) {
        self.objects.push(PageObject {
            id: PageObjectId(self.objects.len()),
            ..object
        });
        self.details.push(details);
    }
}

/// The visible text and images of a page that are not artifacts, with the shapes of elements that
/// have a description.
#[derive(Default)]
pub(crate) struct ReadingObjects {
    /// Those that belong to structure elements.
    pub(crate) tagged: ObjectGroup,
    /// The others.
    pub(crate) untagged: ObjectGroup,
}

impl ReadingObjects {
    /// Divides the objects of `parts`, which `page` is drawn with, by the elements of `structure`.
    pub(crate) fn collect(
        parts: Vec<MarkedPart>,
        page: Option<ObjectId>,
        structure: &DocumentStructure,
    ) -> Self {
        let mut collector = ObjectCollector::new(parts, page, structure);
        collector.collect_part(0);
        collector.found
    }
}

/// What an object belongs to.
pub(crate) enum Membership {
    /// The content of an element.
    Element(TaggedContent),
    /// The decoration of the page.
    Artifact,
    /// Nothing that is stated.
    Unknown,
}

/// A place at which one content stream paints another.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct FormPlace {
    /// The index of the painting content stream.
    part: usize,
    /// The object that stands for the other one.
    object: PageObjectId,
}

/// Finds out what the objects of a page belong to.
pub(crate) struct ObjectCollector<'a> {
    /// The content streams.
    parts: Vec<MarkedPart>,
    /// The indices of those of forms, by where they are painted.
    forms: HashMap<FormPlace, usize>,
    /// The page.
    page: Option<ObjectId>,
    /// The structure of the document.
    structure: &'a DocumentStructure,
    /// The elements of the content of the page.
    elements: HashMap<StructureContent, StructureElementId>,
    /// The number of objects so far.
    count: usize,
    /// The objects so far.
    found: ReadingObjects,
}

impl<'a> ObjectCollector<'a> {
    /// Starts without any objects.
    pub(crate) fn new(
        parts: Vec<MarkedPart>,
        page: Option<ObjectId>,
        structure: &'a DocumentStructure,
    ) -> Self {
        let forms = parts.iter().enumerate();
        let forms = forms.filter_map(|(index, part)| {
            let form = part.form.as_ref()?;
            let place = FormPlace {
                part: form.part,
                object: form.painted_as,
            };
            Some((place, index))
        });
        let mut elements = HashMap::new();
        for tagged in page.map_or(&[][..], |page| structure.page_contents(page)) {
            // Damaged documents can list content twice.
            elements.entry(tagged.content).or_insert(tagged.element);
        }
        Self {
            forms: forms.collect(),
            page,
            structure,
            elements,
            count: 0,
            found: ReadingObjects::default(),
            parts,
        }
    }

    /// Every object that is painted, with the index of its content stream. A form that was read is
    /// not among them, but what is in it is.
    pub(crate) fn painted_objects(&self) -> impl Iterator<Item = (usize, &PageObject)> {
        let parts = self.parts.iter().enumerate();
        let objects = parts
            .flat_map(|(part, content)| content.objects.iter().map(move |object| (part, object)));
        objects.filter(|(part, object)| {
            let place = FormPlace {
                part: *part,
                object: object.id,
            };
            !object.is_form() || !self.forms.contains_key(&place)
        })
    }

    /// Adds the objects of the content stream with this `index`, and those of a form where it is
    /// painted.
    fn collect_part(&mut self, index: usize) {
        let Some(part) = self.parts.get_mut(index) else {
            return;
        };
        for object in mem::take(&mut part.objects) {
            let form = FormPlace {
                part: index,
                object: object.id,
            };
            if let Some(form) = self.forms.get(&form) {
                self.collect_part(*form);
                continue;
            }
            if object.bounds.is_some() {
                self.add(index, object);
            }
        }
    }

    /// Adds `object`, which the content stream with the index `part` paints, unless it is an
    /// artifact.
    fn add(&mut self, part: usize, object: PageObject) {
        let owner = match self.membership(part, object.mark) {
            Membership::Artifact => return,
            Membership::Element(tagged) if self.structure.is_in_artifact(tagged.element) => return,
            Membership::Element(tagged) => Some(tagged),
            Membership::Unknown => None,
        };
        let is_read = matches!(object.kind, PageObjectKind::Text(_) | PageObjectKind::Image);
        if !is_read && !owner.is_some_and(|tagged| self.is_described(tagged.element)) {
            return;
        }
        let details = ReadingObject {
            order: self.count,
            owner,
            replacement: self.replacement(part, object.mark),
            properties: self.properties(part, object.mark),
        };
        self.count = self.count.saturating_add(1);
        let group = match owner {
            Some(_) => &mut self.found.tagged,
            None => &mut self.found.untagged,
        };
        group.push(object, details);
    }

    /// Whether `element` has a description to read out instead of its content.
    fn is_described(&self, element: StructureElementId) -> bool {
        let element = self.structure.element(element);
        element.is_some_and(StructureElement::has_alternative_text)
    }

    /// The marks around the marked content `mark` of the content stream `part`, and that itself,
    /// from the inside out.
    pub(crate) fn marks(
        &self,
        part: usize,
        mark: Option<usize>,
    ) -> impl Iterator<Item = &ContentMark> {
        let marks = self.parts.get(part).map_or(&[][..], |part| &part.marks);
        ContentMark::around(marks, mark)
    }

    /// What content in the marked content `mark` of the content stream `part` belongs to: what the
    /// innermost mark that says so states.
    pub(crate) fn membership(&self, part: usize, mark: Option<usize>) -> Membership {
        let mut place = Some(MarkedPlace { part, mark });
        while let Some(MarkedPlace { part, mark }) = place {
            for mark in self.marks(part, mark) {
                if mark.is_artifact {
                    return Membership::Artifact;
                }
                let identifier = mark.entries.identifier;
                let tagged = identifier.and_then(|identifier| self.tagged(part, identifier));
                if let Some(tagged) = tagged {
                    return Membership::Element(tagged);
                }
            }
            if let Some(tagged) = self.tagged_form(part) {
                return Membership::Element(tagged);
            }
            place = self.painted_at(part);
        }
        Membership::Unknown
    }

    /// Where the form whose content is `part` is painted.
    fn painted_at(&self, part: usize) -> Option<MarkedPlace> {
        let form = self.parts.get(part)?.form.as_ref()?;
        Some(MarkedPlace {
            part: form.part,
            mark: form.painted_in,
        })
    }

    /// The element of the content `identifier` of the content stream `part`.
    pub(crate) fn tagged(&self, part: usize, identifier: u32) -> Option<TaggedContent> {
        let form = self.parts.get(part)?.form.as_ref();
        let content = StructureContent::Marked(MarkedContent {
            page: self.page?,
            form: match form {
                Some(form) => Some(form.object?),
                None => None,
            },
            identifier,
        });
        let element = self.elements.get(&content).copied().or_else(|| {
            self.structure
                .form_content_element(form?.structure_key?, identifier)
        })?;
        Some(TaggedContent { element, content })
    }

    /// The element that the form whose content is `part` belongs to as a whole.
    fn tagged_form(&self, part: usize) -> Option<TaggedContent> {
        let content = StructureContent::ExternalObject {
            object: self.parts.get(part)?.form.as_ref()?.object?,
            page: self.page?,
        };
        let element = *self.elements.get(&content)?;
        Some(TaggedContent { element, content })
    }

    /// The text that content in the marked content `mark` stands for.
    fn replacement(&self, part: usize, mark: Option<usize>) -> Option<Replacement> {
        self.marks(part, mark).find_map(|mark| {
            let entries = &mark.entries;
            let text = entries.actual_text.as_ref();
            Some(Replacement {
                mark: MarkPlace {
                    part,
                    operator: mark.operator,
                },
                text: text.or(entries.alternative_text.as_ref())?.clone(),
            })
        })
    }

    /// What the marks around content in the marked content `mark` say about its text.
    fn properties(&self, part: usize, mark: Option<usize>) -> TextProperties {
        let mut marks = self.marks(part, mark);
        let language = marks.find_map(|mark| mark.entries.language.clone());
        let mut marks = self.marks(part, mark);
        TextProperties {
            language,
            expansion: marks.find_map(|mark| mark.entries.expansion.clone()),
        }
    }
}

/// A place within the marked content of a content stream.
struct MarkedPlace {
    /// The index of the content stream.
    part: usize,
    /// The innermost marked content.
    mark: Option<usize>,
}
