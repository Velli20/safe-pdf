//! Checks of existing documents for accessibility.

use std::collections::HashMap;

use pdf_font_embedding::FontSet;
use pdf_graphics::rect::Rect;
use pdf_object_reader::{object_id::ObjectId, pdf_name::PdfName};
use pdf_object_writer::PdfVersion;
use pdf_page_content::{ContentFlaw, ContentFlawKind, PageAudit, TaggedArea};
use pdf_standards::{
    AccessibilityFinding, AccessibilityFindingKind, Conformance, ConformanceIssue,
    ConformanceSubject, ConformanceViolation, ReviewTopic,
};
use pdf_structure::{
    DocumentStructure, HeaderScope, StructureContent, StructureElement, StructureElementId,
    StructureRole,
};
use pdf_text_engine::FontSystem;

use crate::{edited_document::EditedDocument, error::WriteResult, page_editor::PageEditor};

/// How the version of PDF 2.0 starts in files.
const SECOND_VERSION: &[u8] = b"2";
/// What comes before the version in the header of a file.
const HEADER_PREFIX: &[u8] = b"%PDF-";
/// How much of a file is searched for its header.
const HEADER_LENGTH: usize = 1024;

/// Checks a document by the rules of a standard.
pub(crate) struct AccessibilityCheck<'a> {
    /// The standard.
    standard: Conformance,
    /// The structure of the document.
    structure: DocumentStructure,
    /// The pages.
    pages: PageEditor<'a>,
    /// Loads the fonts of the pages.
    fonts: &'a FontSystem,
    /// Where things are, by the numbers of their objects.
    places: HashMap<u32, FoundPlace>,
    /// What was found so far.
    findings: Vec<AccessibilityFinding>,
}

/// Where something is in the document.
#[derive(Debug, Clone, Copy)]
struct FoundPlace {
    /// The index of the page.
    page: usize,
    /// The extent on the page, if it can be seen.
    bounds: Option<Rect>,
}

impl<'a> AccessibilityCheck<'a> {
    /// Prepares to check the document with the pages `pages` and this `structure`, which has no
    /// changes that are not written yet.
    pub(crate) fn new(
        standard: Conformance,
        structure: DocumentStructure,
        pages: PageEditor<'a>,
        fonts: &'a FontSystem,
    ) -> Self {
        Self {
            standard,
            structure,
            pages,
            fonts,
            places: HashMap::new(),
            findings: Vec::new(),
        }
    }

    /// Lists what breaks the standard, and then what a person has to look at.
    ///
    /// # Errors
    /// Fails when a page or the catalog cannot be read.
    pub(crate) fn run(mut self) -> WriteResult<Vec<AccessibilityFinding>> {
        for index in 0..self.pages.tree.pages().len() {
            self.check_page(index)?;
        }
        self.check_document()?;
        self.check_header_cells();
        // Those about the document as a whole come first.
        self.findings.sort_by_key(|finding| finding.page);
        self.add_reviews();
        Ok(self.findings)
    }

    /// Checks what the page at `index` draws, and notes where its elements and annotations are.
    fn check_page(&mut self, index: usize) -> WriteResult<()> {
        let revised = self.pages.revised_page(index)?;
        let content = revised.content_stream()?;
        let page = revised.page();
        let audit = PageAudit::read(page, content.as_ref(), &self.structure, self.fonts);
        if let Some(object) = page.object_id {
            let whole = FoundPlace {
                page: index,
                bounds: None,
            };
            self.places.insert(object.number, whole);
        }
        for TaggedArea { element, bounds } in &audit.tagged {
            self.place_element(*element, index, *bounds);
        }
        let owners = self.structure.tree.object_elements().into_iter();
        let owners: HashMap<_, _> = owners.map(|(id, element)| (id.number, element)).collect();
        for source in page.annotations.iter().flatten() {
            let bounds = source.rect.map(|bounds| bounds.normalized());
            let place = FoundPlace {
                page: index,
                bounds,
            };
            let Some(number) = source.object_number else {
                continue;
            };
            self.places.insert(number, place);
            if let Some(element) = owners.get(&number) {
                self.place_element(*element, index, bounds);
            }
        }
        for ContentFlaw { kind, bounds } in audit.flaws {
            // PDF 2.0 has artifacts within the structure.
            if kind == ContentFlawKind::MisnestedArtifact && self.standard != Conformance::PdfUa1 {
                continue;
            }
            self.findings.push(AccessibilityFinding {
                kind: AccessibilityFindingKind::Violation(violation_of(kind)),
                object: page.object_id,
                page: Some(index),
                bounds,
            });
        }
        Ok(())
    }

    /// Notes that `element`, and those it is in, have something at `bounds` of the page at `page`.
    /// Only the first page of each counts.
    fn place_element(&mut self, element: StructureElementId, page: usize, bounds: Option<Rect>) {
        for element in self.structure.ancestry(element) {
            let source = self.structure.source(element);
            let Some(object) = source.and_then(|source| source.object) else {
                continue;
            };
            let known = self
                .places
                .entry(object.number)
                .or_insert(FoundPlace { page, bounds });
            if known.page == page {
                known.bounds = match (known.bounds, bounds) {
                    (Some(known), Some(more)) => Some(known.union(&more)),
                    (known, more) => known.or(more),
                };
            }
        }
    }

    /// Checks the objects of the document.
    fn check_document(&mut self) -> WriteResult<()> {
        let document = &*self.pages.document;
        let objects = document.reachable_objects()?;
        let catalog = document.objects().catalog_object()?;
        let metadata = document.metadata_stream()?;
        let value = |name| metadata.as_ref().and_then(|metadata| metadata.value(name));
        let title = value("dc:title");
        let elements: Vec<_> = self
            .structure
            .tree
            .ids()
            .map(|id| self.element_object(id).unwrap_or(catalog))
            .collect();
        let issues = ConformanceSubject {
            objects: &objects,
            // Those of existing content are checked with the pages.
            fonts: &FontSet::default(),
            structure: &self.structure.tree,
            elements: &elements,
            catalog,
            title: title.as_deref(),
            language: self.structure.language.as_deref(),
            version: document.declared_version()?,
            is_encrypted: document.source.origin().decryptor().is_some(),
        }
        .check(&[self.standard]);

        let part = match self.standard {
            Conformance::PdfUa2 => "2",
            _ => "1",
        };
        if value("pdfuaid:part").as_deref() != Some(part) {
            self.add_violation(ConformanceViolation::MissingIdentification, None);
        }
        for ConformanceIssue {
            violation, object, ..
        } in issues
        {
            let is_about_content = matches!(
                violation,
                ConformanceViolation::UntaggedContent | ConformanceViolation::MisnestedArtifact
            );
            // The pages were checked with their places, by what they use as well.
            if !is_about_content || object.is_none() {
                self.add_violation(violation, object);
            }
        }
        Ok(())
    }

    /// The object that holds the element `id`, or else the innermost one around it.
    fn element_object(&self, id: StructureElementId) -> Option<ObjectId> {
        let mut around = self.structure.ancestry(id);
        around.find_map(|id| self.structure.source(id)?.object)
    }

    /// Checks that the header cells of tables state which cells they describe, unless other cells
    /// list their headers.
    fn check_header_cells(&mut self) {
        let mut unstated = Vec::new();
        for table in self.elements_with(|element| *element.role.standard() == StructureRole::Table)
        {
            let cells = self.descendants(table);
            let lists_headers = cells.iter().any(|cell| {
                let source = self.structure.source(*cell);
                source.is_some_and(|source| source.lists_headers)
            });
            if lists_headers {
                continue;
            }
            unstated.extend(cells.into_iter().filter(|cell| {
                let element = self.structure.element(*cell);
                element.is_some_and(|element| {
                    *element.role.standard() == StructureRole::TableHeader(HeaderScope::Unstated)
                })
            }));
        }
        for cell in unstated {
            let object = self.element_object(cell);
            self.add_violation(ConformanceViolation::MissingHeaderScope, object);
        }
    }

    /// The elements in the tree for which `is_wanted` returns `true`, in reading order.
    fn elements_with(
        &self,
        is_wanted: impl Fn(&StructureElement) -> bool,
    ) -> Vec<StructureElementId> {
        let elements = self.structure.tree.reading_order();
        elements
            .filter(|id| self.structure.element(*id).is_some_and(&is_wanted))
            .collect()
    }

    /// The elements in `id`.
    fn descendants(&self, id: StructureElementId) -> Vec<StructureElementId> {
        let mut found = Vec::new();
        let mut pending = vec![id];
        while let Some(next) = pending.pop() {
            let content = self.structure.element(next).map(StructureElement::content);
            let content = content.unwrap_or_default().iter();
            let children: Vec<_> = content.filter_map(StructureContent::element).collect();
            found.extend(&children);
            pending.extend(children);
        }
        found
    }

    /// Adds what only a person can tell.
    fn add_reviews(&mut self) {
        if self.structure.is_tagged() {
            for topic in [
                ReviewTopic::ReadingOrder,
                ReviewTopic::Headings,
                ReviewTopic::Artifacts,
                ReviewTopic::Language,
            ] {
                self.add(AccessibilityFindingKind::Review(topic), None);
            }
        }
        self.add(AccessibilityFindingKind::Review(ReviewTopic::Color), None);
        for id in self.elements_with(|element| element.review_topic().is_some()) {
            let topic = self
                .structure
                .element(id)
                .and_then(StructureElement::review_topic);
            if let Some(topic) = topic {
                let object = self.element_object(id);
                self.add(AccessibilityFindingKind::Review(topic), object);
            }
        }
    }

    /// Adds `violation` by `object`, or by the document as a whole.
    fn add_violation(&mut self, violation: ConformanceViolation, object: Option<ObjectId>) {
        self.add(AccessibilityFindingKind::Violation(violation), object);
    }

    /// Adds a finding about `object`, with its place.
    fn add(&mut self, kind: AccessibilityFindingKind, object: Option<ObjectId>) {
        let place = object.and_then(|object| self.places.get(&object.number));
        self.findings.push(AccessibilityFinding {
            kind,
            object,
            page: place.map(|place| place.page),
            bounds: place.and_then(|place| place.bounds),
        });
    }
}

/// Tells what about an element a person has to judge.
trait ReviewedElement {
    /// What has to be judged, if anything.
    fn review_topic(&self) -> Option<ReviewTopic>;
}

impl ReviewedElement for StructureElement {
    fn review_topic(&self) -> Option<ReviewTopic> {
        match self.role.standard() {
            StructureRole::Figure | StructureRole::Formula if self.has_alternative_text() => {
                Some(ReviewTopic::AlternativeText)
            }
            StructureRole::Table => Some(ReviewTopic::TableHeaders),
            _ => None,
        }
    }
}

/// The rule of the standards that content with a flaw of the kind `kind` breaks.
fn violation_of(kind: ContentFlawKind) -> ConformanceViolation {
    match kind {
        ContentFlawKind::Untagged => ConformanceViolation::UntaggedContent,
        ContentFlawKind::MisnestedArtifact => ConformanceViolation::MisnestedArtifact,
        ContentFlawKind::UnembeddedFont => ConformanceViolation::UnembeddedFont,
        ContentFlawKind::UnmappedGlyph => ConformanceViolation::UnmappedGlyph,
        ContentFlawKind::MissingGlyph => ConformanceViolation::MissingGlyph,
    }
}

impl EditedDocument {
    /// The version the document declares in its catalog, or else in the header of its file.
    ///
    /// # Errors
    /// Fails when the catalog cannot be read.
    fn declared_version(&self) -> WriteResult<PdfVersion> {
        let stated: Option<PdfName> = self.reader().lenient(&self.catalog()?, b"Version");
        let file = self.source.origin().bytes();
        let start = file.get(..HEADER_LENGTH).unwrap_or(file);
        let mut headers = start.windows(HEADER_PREFIX.len().saturating_add(1));
        let header = headers.find_map(|bytes| bytes.strip_prefix(HEADER_PREFIX));
        let is_second = match &stated {
            Some(stated) => stated.as_bytes().starts_with(SECOND_VERSION),
            None => header == Some(SECOND_VERSION),
        };
        Ok(if is_second {
            PdfVersion::V2_0
        } else {
            PdfVersion::V1_7
        })
    }
}
