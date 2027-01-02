//! Checks of documents against the standards they are saved as.

use pdf_font_embedding::FontSet;
use pdf_object_reader::{ObjectReader, dictionary::Dictionary, object_id::ObjectId};
use pdf_object_writer::{ObjectStore, PdfVersion};
use pdf_structure::StructureTree;

use crate::{
    annotation_rules::AnnotationRules,
    conformance::{Conformance, ConformanceIssue, ConformanceViolation},
    declaration_rules::DeclarationRules,
    font_rules::FontRules,
    object_rules::ObjectRules,
    output_profiles::OutputProfiles,
    report::ConformanceReport,
    structure_rules::StructureRules,
};

/// The parts of a document that decide whether it meets a standard. Its objects have to be
/// complete, since they are checked as they will be written.
#[derive(Clone, Copy)]
pub struct ConformanceSubject<'a> {
    /// The objects.
    pub objects: &'a ObjectStore,
    /// The embedded fonts, with the glyphs drawn.
    pub fonts: &'a FontSet,
    /// The logical structure.
    pub structure: &'a StructureTree,
    /// The objects of the structure elements, indexed by the identity of each.
    pub elements: &'a [ObjectId],
    /// The object of the catalog.
    pub catalog: ObjectId,
    /// The title.
    pub title: Option<&'a str>,
    /// The natural language.
    pub language: Option<&'a str>,
    /// The version the file declares.
    pub version: PdfVersion,
    /// Whether the file is encrypted.
    pub is_encrypted: bool,
}

impl ConformanceSubject<'_> {
    /// Lists every way the document breaks `standards`.
    ///
    /// Objects are checked whether the document uses them or not.
    #[must_use]
    pub fn check(&self, standards: &[Conformance]) -> Vec<ConformanceIssue> {
        standards
            .iter()
            .flat_map(|conformance| self.report(*conformance).issues)
            .collect()
    }

    /// Checks the document against `conformance`.
    fn report(&self, conformance: Conformance) -> ConformanceReport {
        let mut report = ConformanceReport::new(conformance);
        self.check_document(&mut report);
        FontRules { fonts: self.fonts }.check(&mut report);

        let reader = ObjectReader::new(self.objects);
        let catalog: Dictionary = reader.read_indirect(self.catalog).unwrap_or_default();
        let output = OutputProfiles::read(&catalog, &reader);
        if conformance.is_archival() {
            output.check(&mut report);
        }
        for (id, object) in self.objects.iter() {
            ObjectRules {
                reader: &reader,
                output: &output,
                report: report.of(id),
            }
            .check(object);
        }
        AnnotationRules {
            tree: self.structure,
            reader: &reader,
        }
        .check(&mut report);
        if conformance.is_accessible() {
            StructureRules {
                tree: self.structure,
                elements: self.elements,
            }
            .check(&mut report);
            DeclarationRules {
                catalog: &catalog,
                reader: &reader,
            }
            .check(&mut report);
        }
        report
    }

    /// Checks what the document says about itself and how it is saved.
    fn check_document(&self, report: &mut ConformanceReport) {
        let conformance = report.conformance;
        report.require(
            self.version == conformance.version(),
            ConformanceViolation::WrongVersion,
        );
        if conformance.is_archival() {
            report.require(!self.is_encrypted, ConformanceViolation::Encrypted);
        }
        if !conformance.is_accessible() {
            return;
        }
        let title = self.title.unwrap_or_default();
        report.require(!title.is_empty(), ConformanceViolation::MissingTitle);
        report.require(
            self.language.is_some(),
            ConformanceViolation::MissingLanguage,
        );
        report.require(
            !self.structure.is_empty(),
            ConformanceViolation::UntaggedContent,
        );
        let languages = self
            .structure
            .elements()
            .iter()
            .filter_map(|element| element.language.as_deref())
            .chain(self.language);
        for language in languages {
            report.require(
                LanguageTag(language).is_valid(),
                ConformanceViolation::InvalidLanguage,
            );
        }
    }
}

/// A natural language, such as `en-US`.
struct LanguageTag<'a>(&'a str);

impl LanguageTag<'_> {
    /// Whether the tag has the form of one: a language and any number of refinements.
    fn is_valid(&self) -> bool {
        let mut parts = self.0.split('-');
        let is_language = parts.next().is_some_and(|language| {
            matches!(language.len(), 1..=8)
                && language.bytes().all(|byte| byte.is_ascii_alphabetic())
        });
        is_language
            && parts.all(|part| {
                matches!(part.len(), 1..=8) && part.bytes().all(|byte| byte.is_ascii_alphanumeric())
            })
    }
}
