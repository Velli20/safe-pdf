use bytes::Bytes;

use crate::catalog::Catalog;
use crate::diagnostic::PdfReadDiagnostic;
use crate::document::PdfDocument;
use crate::document_origin::DocumentOrigin;
use crate::encrypt_objects::EncryptObjectSource;
use crate::encryption_context::EncryptionContext;
use crate::error::PdfReaderError;
use crate::object_loader::ObjectLoader;
use crate::report::PdfReadReport;
use pdf_object_collection::object_collection::ObjectCollection;
use pdf_object_reader::{ObjectReader, cross_reference_table::CrossReferenceTable};
use pdf_parser::parser::PdfParser;
use pdf_xref::xref_builder::XrefBuilder;

/// Reads PDF documents from byte buffers.
///
/// Stream bodies that stay encoded share the input buffer instead of copying it, so the
/// document keeps the buffer alive, both for such streams and as its [`DocumentOrigin`].
#[derive(Default)]
pub struct PdfReader;

impl PdfReader {
    /// Reads a PDF and returns both the document and recoverable read diagnostics.
    pub fn read_with_report(
        &self,
        input: impl Into<Bytes>,
        password: Option<&[u8]>,
    ) -> Result<PdfReadReport, PdfReaderError> {
        let input = input.into();
        self.check_version(&mut PdfParser::from(input.as_ref()))?;

        let CrossReferenceTable { entries, trailer } = XrefBuilder::new(&input).build()?;
        let mut diagnostics = Vec::new();
        let encryption = EncryptionContext::from_trailer(
            &trailer,
            &EncryptObjectSource::new(&entries, &input),
            password,
            &mut diagnostics,
        )?;
        let objects =
            ObjectLoader::new(&entries, &input, encryption.as_ref(), &mut diagnostics).load()?;
        let highest_object_number = entries.keys().next_back().copied().unwrap_or_default();
        let origin = DocumentOrigin::new(
            input,
            trailer,
            highest_object_number,
            encryption.map(EncryptionContext::into_decryptor),
        );
        let document = self.read_document(origin, objects, &mut diagnostics)?;

        Ok(PdfReadReport::new(document, diagnostics))
    }

    /// Reads a PDF and discards recoverable diagnostics.
    pub fn read_from_bytes(
        &self,
        input: impl Into<Bytes>,
        password: Option<&[u8]>,
    ) -> Result<PdfDocument, PdfReaderError> {
        self.read_with_report(input, password)
            .map(PdfReadReport::into_document)
    }

    /// Rejects documents whose optional header declares an unsupported major version.
    fn check_version(&self, parser: &mut PdfParser) -> Result<(), PdfReaderError> {
        match parser.parse_header_in_opening_bytes()? {
            Some(version) if version.major() > 2 => Err(PdfReaderError::UnsupportedVersion(
                version.major(),
                version.minor(),
            )),
            _ => Ok(()),
        }
    }

    /// Decodes the catalog referenced by the trailer into a document.
    fn read_document(
        &self,
        origin: DocumentOrigin,
        objects: ObjectCollection,
        diagnostics: &mut Vec<PdfReadDiagnostic>,
    ) -> Result<PdfDocument, PdfReaderError> {
        let reader = ObjectReader::new(objects);
        let catalog = reader.required::<Catalog>(&origin.trailer().dictionary, b"Root")?;
        Ok(catalog.into_document(reader, origin, diagnostics))
    }
}
