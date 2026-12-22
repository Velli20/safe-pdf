use bytes::Bytes;

use crate::catalog::Catalog;
use crate::diagnostic::PdfReadDiagnostic;
use crate::document::PdfDocument;
use crate::encrypt_objects::EncryptObjectSource;
use crate::encryption_context::EncryptionContext;
use crate::error::PdfReaderError;
use crate::object_loader::ObjectLoader;
use crate::report::PdfReadReport;
use pdf_object_collection::object_collection::ObjectCollection;
use pdf_object_reader::{
    ObjectReader, cross_reference_table::CrossReferenceTable, dictionary::Dictionary,
    object_variant::ObjectVariant, trailer::Trailer, version::Version,
};
use pdf_parser::parser::PdfParser;
use pdf_xref::xref_builder::XrefBuilder;

/// Reads PDF documents from byte buffers.
///
/// Stream bodies that stay encoded share the input buffer instead of copying it, so the
/// document keeps the buffer alive while it holds such a stream.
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
        let version = self.check_version(&mut PdfParser::from(input.as_ref()))?;

        let CrossReferenceTable {
            entries,
            mut trailer,
        } = XrefBuilder::new(&input).build()?;
        let mut diagnostics = Vec::new();
        let encryption = EncryptionContext::from_trailer(
            &mut trailer,
            &EncryptObjectSource::new(&entries, &input),
            password,
            &mut diagnostics,
        )?;
        let objects = ObjectLoader::new(&entries, &input, encryption, &mut diagnostics).load()?;
        let document = self.read_document(version, &trailer, objects, &mut diagnostics)?;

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

    /// Rejects documents whose optional header declares an unsupported major version,
    /// returning the parsed version or 1.7 when the header omits one.
    fn check_version(&self, parser: &mut PdfParser) -> Result<Version, PdfReaderError> {
        match parser.parse_header_in_opening_bytes()? {
            Some(version) if version.major() > 2 => Err(PdfReaderError::UnsupportedVersion(
                version.major(),
                version.minor(),
            )),
            Some(version) => Ok(version),
            None => Ok(Version::new(1, 7)),
        }
    }

    /// Decodes the catalog referenced by the trailer into a document.
    fn read_document(
        &self,
        version: Version,
        trailer: &Trailer,
        objects: ObjectCollection,
        diagnostics: &mut Vec<PdfReadDiagnostic>,
    ) -> Result<PdfDocument, PdfReaderError> {
        let reader = ObjectReader::new(objects);
        let root_id = match trailer.dictionary.get(b"Root") {
            Some(ObjectVariant::Reference(id)) => Some(*id),
            _ => None,
        };
        let info_id = match trailer.dictionary.get(b"Info") {
            Some(ObjectVariant::Reference(id)) => Some(*id),
            _ => None,
        };
        let info = reader
            .optional::<Dictionary>(&trailer.dictionary, b"Info")
            .ok()
            .flatten();
        let catalog = reader.required::<Catalog>(&trailer.dictionary, b"Root")?;
        Ok(catalog.into_document(version, root_id, info_id, info, reader, diagnostics))
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::PdfReader;
    use pdf_object_reader::object_id::ObjectId;

    fn build_pdf_with_info() -> Vec<u8> {
        let mut data = Vec::new();
        data.extend_from_slice(b"%PDF-1.6\n");

        let obj1_offset = data.len();
        data.extend_from_slice(b"1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n");

        let obj2_offset = data.len();
        data.extend_from_slice(
            b"2 0 obj\n<< /Type /Pages /Kids [3 0 R 4 0 R] /Count 2 >>\nendobj\n",
        );

        let obj3_offset = data.len();
        data.extend_from_slice(
            b"3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] >>\nendobj\n",
        );

        let obj4_offset = data.len();
        data.extend_from_slice(
            b"4 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 595 842] >>\nendobj\n",
        );

        let obj5_offset = data.len();
        data.extend_from_slice(
            b"5 0 obj\n<< /Title (Safe PDF Test) /Author (Test Suite) >>\nendobj\n",
        );

        let xref_offset = data.len();
        data.extend_from_slice(b"xref\n0 6\n");
        data.extend_from_slice(b"0000000000 65535 f \n");
        for offset in [
            obj1_offset,
            obj2_offset,
            obj3_offset,
            obj4_offset,
            obj5_offset,
        ] {
            data.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
        }
        data.extend_from_slice(b"trailer\n<< /Size 6 /Root 1 0 R /Info 5 0 R >>\n");
        data.extend_from_slice(format!("startxref\n{xref_offset}\n%%EOF\n").as_bytes());
        data
    }

    #[test]
    fn reader_retains_version_root_page_ids_and_info() {
        let document = PdfReader
            .read_from_bytes(build_pdf_with_info(), None)
            .expect("document should read");

        assert_eq!(document.version().major(), 1);
        assert_eq!(document.version().minor(), 6);
        assert_eq!(document.root_id(), Some(ObjectId::new(1, 0)));
        assert_eq!(document.page_count(), 2);
        assert_eq!(document.page_object_id(0), Some(ObjectId::new(3, 0)));
        assert_eq!(document.page_object_id(1), Some(ObjectId::new(4, 0)));
        assert_eq!(document.page_object_id(2), None);
        assert_eq!(
            document.page_object_ids(),
            &[Some(ObjectId::new(3, 0)), Some(ObjectId::new(4, 0))]
        );
        assert_eq!(document.info_id(), Some(ObjectId::new(5, 0)));

        let info = document.info().expect("info dictionary should be present");
        let Some(pdf_object_reader::object_variant::ObjectVariant::String(title)) =
            info.get(b"Title")
        else {
            panic!("title should be a string");
        };
        assert_eq!(title.bytes.as_bytes(), b"Safe PDF Test");
    }
}
