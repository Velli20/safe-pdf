//! Checks of the logical structure.

use std::collections::BTreeMap;

use pdf_annotation_core::metadata::AnnotationFlags;
use pdf_document_edit::field_ancestry::FieldAncestry;
use pdf_object_reader::{
    ObjectReader, dictionary::Dictionary, object_id::ObjectId, object_variant::ObjectVariant,
    pdf_name::PdfName,
};
use pdf_object_writer::ObjectStore;

use crate::{
    conformance::{Conformance, ConformanceReport, ConformanceViolation, ObjectReport},
    structure_role::{ListNumbering, StructureRole},
    structure_tree::{
        CellSpan, StructureContent, StructureElement, StructureElementId, StructureTree,
    },
};

/// The structure types PDF 1.7 defines.
const STANDARD_TYPES: [&[u8]; 49] = [
    b"Document",
    b"Part",
    b"Art",
    b"Sect",
    b"Div",
    b"BlockQuote",
    b"Caption",
    b"TOC",
    b"TOCI",
    b"Index",
    b"NonStruct",
    b"Private",
    b"P",
    b"H",
    b"H1",
    b"H2",
    b"H3",
    b"H4",
    b"H5",
    b"H6",
    b"L",
    b"LI",
    b"Lbl",
    b"LBody",
    b"Table",
    b"TR",
    b"TH",
    b"TD",
    b"THead",
    b"TBody",
    b"TFoot",
    b"Span",
    b"Quote",
    b"Note",
    b"Reference",
    b"BibEntry",
    b"Code",
    b"Link",
    b"Annot",
    b"Ruby",
    b"RB",
    b"RT",
    b"RP",
    b"Warichu",
    b"WT",
    b"WP",
    b"Figure",
    b"Formula",
    b"Form",
];

/// Checks structure elements and the annotations that belong to them.
pub(crate) struct StructureRules<'a> {
    /// The elements.
    pub(crate) tree: &'a StructureTree,
    /// The objects of the elements, indexed by the identity of each.
    pub(crate) elements: &'a [ObjectId],
    /// Reads the annotations.
    pub(crate) reader: &'a ObjectReader<&'a ObjectStore>,
}

impl StructureRules<'_> {
    /// Adds what is wrong with the structure to `report`.
    pub(crate) fn check(&self, report: &mut ConformanceReport) {
        for (element, object) in self.tree.elements().iter().zip(self.elements) {
            let mut report = report.of(*object);
            element.check_text(&mut report);
            self.check_children(element, &mut report);
            element.check_name(&mut report);
        }
        for root in self.tree.roots() {
            let Some(object) = root.select(self.elements) else {
                continue;
            };
            let role = self.standard_role(*root);
            let is_allowed = role.is_some_and(|role| StructureRole::Document.allows_child(role));
            report
                .of(*object)
                .require(is_allowed, ConformanceViolation::MisplacedElement);
        }
        // PDF/UA-2 leaves the levels to the author.
        if report.conformance == Conformance::PdfUa1 {
            self.check_headings(report);
        }
        self.check_annotations(report);
    }

    /// Checks the elements and other content of `element`.
    fn check_children(&self, element: &StructureElement, report: &mut ObjectReport<'_>) {
        let role = element.role.standard();
        for content in element.content() {
            let is_allowed = match content {
                StructureContent::Element(child) => self
                    .standard_role(*child)
                    .is_some_and(|child| role.allows_child(child)),
                _ => role.allows_content(),
            };
            report.require(is_allowed, ConformanceViolation::MisplacedElement);
        }
        match role {
            StructureRole::Table => {
                report.require(
                    self.is_regular_table(element),
                    ConformanceViolation::IrregularTable,
                );
            }
            StructureRole::List(ListNumbering::None) => {
                let has_labels = self
                    .children(element)
                    .flat_map(|item| self.children(item))
                    .any(|child| *child.role.standard() == StructureRole::ListLabel);
                report.require(!has_labels, ConformanceViolation::MissingListNumbering);
            }
            _ => {}
        }
    }

    /// Whether the cells of `table` cover the same number of columns in every row.
    fn is_regular_table(&self, table: &StructureElement) -> bool {
        let rows: Vec<_> = self
            .children(table)
            .filter(|child| *child.role.standard() == StructureRole::TableRow)
            .collect();
        let mut covered = vec![0_usize; rows.len()];
        for (index, row) in rows.iter().enumerate() {
            for cell in self.children(row) {
                let CellSpan { columns, rows } = cell.cell_span;
                let Some(end) = index.checked_add(rows) else {
                    return false;
                };
                let Some(covered) = covered.get_mut(index..end) else {
                    return false;
                };
                for count in covered {
                    *count = count.saturating_add(columns);
                }
            }
        }
        covered
            .iter()
            .zip(covered.iter().skip(1))
            .all(|(row, next)| row == next)
    }

    /// Checks that each heading is at most one level below the one before it.
    fn check_headings(&self, report: &mut ConformanceReport) {
        let mut previous = 0_u8;
        // The next element in reading order is on top.
        let mut pending: Vec<StructureElementId> =
            self.tree.roots().iter().rev().copied().collect();
        while let Some(id) = pending.pop() {
            let Ok(element) = self.tree.element(id) else {
                continue;
            };
            let role = element.role.standard();
            // Deeper headings than PDF 1.7 knows are paragraphs.
            if let StructureRole::Heading(level) = role
                && role.mapped_to().is_none()
            {
                if let Some(object) = id.select(self.elements) {
                    report.of(*object).require(
                        *level <= previous.saturating_add(1),
                        ConformanceViolation::SkippedHeadingLevel,
                    );
                }
                previous = *level;
            }
            pending.extend(
                element
                    .content()
                    .iter()
                    .rev()
                    .filter_map(|content| match content {
                        StructureContent::Element(child) => Some(*child),
                        _ => None,
                    }),
            );
        }
    }

    /// Checks that annotations are in elements for their kind and have a description.
    fn check_annotations(&self, report: &mut ConformanceReport) {
        let mut parents = BTreeMap::new();
        for element in self.tree.elements() {
            for content in element.content() {
                if let StructureContent::Annotation { annotation, .. } = content {
                    parents.insert(annotation.id(), element);
                }
            }
        }
        for (id, object) in self.reader.source().iter() {
            let ObjectVariant::Dictionary(annotation) = object else {
                continue;
            };
            let kind: Option<PdfName> = self.reader.lenient(annotation, b"Type");
            if kind.is_none_or(|kind| kind.as_bytes() != b"Annot") {
                continue;
            }
            self.check_annotation(annotation, parents.get(&id).copied(), &mut report.of(id));
        }
    }

    /// Checks `annotation`, which belongs to `parent`.
    fn check_annotation(
        &self,
        annotation: &Dictionary,
        parent: Option<&StructureElement>,
        report: &mut ObjectReport<'_>,
    ) {
        let subtype: Option<PdfName> = self.reader.lenient(annotation, b"Subtype");
        let subtype = subtype.as_deref().unwrap_or_default();
        let flags: Option<i32> = self.reader.lenient(annotation, b"F");
        let flags = AnnotationFlags::from_bits_retain(flags.unwrap_or_default());
        if subtype == b"Popup" || flags.contains(AnnotationFlags::HIDDEN) {
            return;
        }

        let is_placed = parent.is_some_and(|parent| {
            let is_alone = match report.conformance() {
                Conformance::PdfUa1 => parent.content().len() == 1,
                _ => parent.annotation_count() == 1,
            };
            match (subtype, parent.role.standard()) {
                (b"Link", StructureRole::Link) => true,
                (b"Widget", StructureRole::Form) => is_alone,
                (b"Link" | b"Widget", _) => false,
                (_, role) => *role == StructureRole::Annotation,
            }
        });
        report.require(is_placed, ConformanceViolation::MisplacedAnnotation);

        let has_contents = self.has_text(annotation, b"Contents");
        let has_alternative_text = parent.is_some_and(StructureElement::has_alternative_text);
        let is_described = match (report.conformance(), subtype) {
            (_, b"Widget") => {
                // A widget can be its own field.
                let field = FieldAncestry::above(annotation, self.reader).next();
                let is_labeled = self.has_text(annotation, b"TU")
                    || field.is_some_and(|field| self.has_text(&field.entries, b"TU"));
                is_labeled || has_contents || has_alternative_text
            }
            (Conformance::PdfUa1, b"Link") => has_contents,
            (Conformance::PdfUa1, _) => has_contents || has_alternative_text,
            (_, b"Ink") => has_contents,
            (_, b"Stamp") => has_contents || annotation.get(b"Name").is_some(),
            _ => true,
        };
        report.require(is_described, ConformanceViolation::MissingAlternativeText);
    }

    /// The child elements of `element`.
    fn children(&self, element: &StructureElement) -> impl Iterator<Item = &StructureElement> {
        element
            .content()
            .iter()
            .filter_map(|content| match content {
                StructureContent::Element(child) => self.tree.element(*child).ok(),
                _ => None,
            })
    }

    /// The standard type of the element `id`.
    fn standard_role(&self, id: StructureElementId) -> Option<&StructureRole> {
        self.tree
            .element(id)
            .ok()
            .map(|element| element.role.standard())
    }

    /// Whether the entry `key` is a text that is not empty.
    fn has_text(&self, dictionary: &Dictionary, key: &[u8]) -> bool {
        self.reader
            .lenient(dictionary, key)
            .is_some_and(|text: String| !text.is_empty())
    }
}

impl StructureElement {
    /// Checks that a figure or formula can be read out.
    fn check_text(&self, report: &mut ObjectReport<'_>) {
        let needs_text = match self.role.standard() {
            StructureRole::Figure => true,
            StructureRole::Formula => report.conformance() == Conformance::PdfUa1,
            _ => false,
        };
        report.require(
            !needs_text || self.has_alternative_text() || self.actual_text.is_some(),
            ConformanceViolation::MissingAlternativeText,
        );
    }

    /// Checks that a type of the document's own does not replace a standard one.
    fn check_name(&self, report: &mut ObjectReport<'_>) {
        let mut role = &self.role;
        while let StructureRole::Custom { name, standard } = role {
            report.require(
                !STANDARD_TYPES.contains(&name.as_bytes()),
                ConformanceViolation::RemappedStandardType,
            );
            role = standard;
        }
    }

    /// Whether there is a description to read out.
    fn has_alternative_text(&self) -> bool {
        self.alternative_text
            .as_deref()
            .is_some_and(|text| !text.is_empty())
    }

    /// The number of annotations in the element.
    fn annotation_count(&self) -> usize {
        self.content()
            .iter()
            .filter(|content| matches!(content, StructureContent::Annotation { .. }))
            .count()
    }
}

impl StructureRole {
    /// Whether an element of this standard type can contain one of the standard type `child`.
    fn allows_child(&self, child: &Self) -> bool {
        match self {
            Self::List(_) => matches!(child, Self::List(_) | Self::ListItem | Self::Caption),
            Self::ListItem => matches!(child, Self::ListLabel | Self::ListBody),
            Self::Table => matches!(child, Self::TableRow | Self::Caption),
            Self::TableRow => matches!(child, Self::TableHeader(_) | Self::TableData),
            _ => !matches!(
                child,
                Self::ListItem
                    | Self::ListBody
                    | Self::TableRow
                    | Self::TableHeader(_)
                    | Self::TableData
            ),
        }
    }

    /// Whether an element of this standard type can contain anything but elements.
    fn allows_content(&self) -> bool {
        !matches!(
            self,
            Self::List(_) | Self::ListItem | Self::Table | Self::TableRow
        )
    }
}
