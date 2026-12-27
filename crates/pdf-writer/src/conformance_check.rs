//! Checks of documents against the standards they are saved as.

use pdf_object_reader::{ObjectReader, dictionary::Dictionary, object_id::ObjectId};
use pdf_object_writer::ObjectRef;

use crate::{
    catalog::Catalog,
    conformance::{Conformance, ConformanceReport, ConformanceViolation},
    conformance_color::OutputProfiles,
    conformance_fonts::FontRules,
    conformance_objects::ObjectRules,
    conformance_structure::StructureRules,
    document_assets::DocumentAssets,
    error::{WriteError, WriteResult},
    metadata::DocumentMetadata,
    save_options::SaveOptions,
};

/// The parts of a document that decide whether it meets a standard. Its objects have to be
/// complete, since they are checked as they will be written.
pub(crate) struct ConformanceSubject<'a> {
    /// The objects, fonts and structure.
    pub(crate) assets: &'a DocumentAssets,
    /// What the document says about itself.
    pub(crate) metadata: &'a DocumentMetadata,
    /// The catalog.
    pub(crate) catalog: ObjectRef<Catalog>,
    /// The objects of the structure elements, indexed by the identity of each.
    pub(crate) elements: &'a [ObjectId],
    /// How the document is to be saved.
    pub(crate) options: &'a SaveOptions,
}

impl ConformanceSubject<'_> {
    /// Checks the document against the standards its options name.
    ///
    /// Objects are checked whether the document uses them or not.
    ///
    /// # Errors
    /// Fails with every way the document breaks the standards.
    pub(crate) fn check(&self) -> WriteResult<()> {
        let issues: Vec<_> = self
            .options
            .conformance
            .iter()
            .flat_map(|conformance| self.report(*conformance).issues)
            .collect();
        if issues.is_empty() {
            return Ok(());
        }
        Err(WriteError::Conformance(issues))
    }

    /// Checks the document against `conformance`.
    fn report(&self, conformance: Conformance) -> ConformanceReport {
        let mut report = ConformanceReport::new(conformance);
        self.check_document(&mut report);
        FontRules {
            fonts: &self.assets.fonts,
        }
        .check(&mut report);

        let reader = ObjectReader::new(&self.assets.objects);
        let catalog: Dictionary = reader.read_indirect(self.catalog.id()).unwrap_or_default();
        let output = OutputProfiles::read(&catalog, &reader);
        if conformance.is_archival() {
            output.check(&mut report);
        }
        for (id, object) in self.assets.objects.iter() {
            ObjectRules {
                reader: &reader,
                output: &output,
                report: report.of(id),
            }
            .check(object);
        }
        if conformance.is_accessible() {
            StructureRules {
                tree: &self.assets.structure,
                elements: self.elements,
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
            self.options.version == conformance.version(),
            ConformanceViolation::WrongVersion,
        );
        if conformance.is_archival() {
            report.require(
                self.options.encryption.is_none(),
                ConformanceViolation::Encrypted,
            );
        }
        if !conformance.is_accessible() {
            return;
        }
        let title = self.metadata.title.as_deref().unwrap_or_default();
        report.require(!title.is_empty(), ConformanceViolation::MissingTitle);
        report.require(
            self.metadata.language.is_some(),
            ConformanceViolation::MissingLanguage,
        );
        report.require(
            !self.assets.structure.is_empty(),
            ConformanceViolation::UntaggedContent,
        );
        let languages = self
            .assets
            .structure
            .elements()
            .iter()
            .filter_map(|element| element.language.as_deref())
            .chain(self.metadata.language.as_deref());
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
