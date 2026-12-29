//! The trailer of a file revision.

use pdf_encryption::{EncryptionError, EntropySource};
use pdf_object_reader::{
    dictionary::Dictionary, object_id::ObjectId, object_variant::ObjectVariant,
    pdf_string::PdfString, string_kind::StringKind,
};
use pdf_xref::trailer::Trailer;

use crate::{
    error::{WriteError, WriteResult},
    file_writer::DocumentRoots,
};

/// Trailer entries that describe one cross-reference section rather than the document.
const SECTION_KEYS: [&[u8]; 7] = [
    b"Type",
    b"W",
    b"Index",
    b"Length",
    b"Filter",
    b"DecodeParms",
    b"XRefStm",
];

/// The trailer entries of a revision. Its default is the trailer of a new file.
#[derive(Default)]
pub(crate) struct RevisionTrailer {
    /// The entries so far.
    entries: Dictionary,
}

impl RevisionTrailer {
    /// Starts the trailer of an update to the file that ends with `previous`, keeping what it
    /// says about the document.
    ///
    /// # Errors
    /// Fails when the file has no intact cross-reference section to follow.
    pub(crate) fn following(previous: &Trailer) -> WriteResult<Self> {
        let offset = previous.offset.ok_or(WriteError::NoCrossReferenceSection)?;
        let mut entries = previous.dictionary.as_ref().clone();
        for key in SECTION_KEYS {
            entries.take(key);
        }
        entries.insert(b"Prev", ObjectVariant::Integer(offset.try_into()?));
        Ok(Self { entries })
    }

    /// Gives the revision its `/ID`: the first string identifies the document and stays, the
    /// second identifies the revision.
    ///
    /// An encrypted file without an identifier is left without one, because its key may have
    /// been derived from the absence. So is one with an identifier of another form.
    ///
    /// # Errors
    /// Fails when `entropy` does.
    pub(crate) fn refresh_identifier(
        &mut self,
        entropy: &mut dyn EntropySource,
    ) -> WriteResult<()> {
        let permanent = match self.entries.get(b"ID") {
            Some(ObjectVariant::Array(strings)) => strings.first().cloned(),
            Some(_) => return Ok(()),
            None if self.entries.get(b"Encrypt").is_some() => return Ok(()),
            None => None,
        };
        let mut bytes = [0; 16];
        entropy.fill(&mut bytes).map_err(EncryptionError::Entropy)?;
        let revision = PdfString::from(bytes, StringKind::Hexadecimal);
        let permanent = permanent.unwrap_or_else(|| revision.clone());
        self.entries.insert(
            b"ID",
            ObjectVariant::Array(vec![permanent, revision].into()),
        );
        Ok(())
    }

    /// Refers to the catalog and information dictionary.
    pub(crate) fn refer_to(&mut self, roots: DocumentRoots) {
        self.entries
            .insert(b"Root", ObjectVariant::Reference(roots.catalog.id()));
        if let Some(information) = roots.information {
            self.entries
                .insert(b"Info", ObjectVariant::Reference(information.id()));
        }
    }

    /// Refers to the encryption dictionary.
    pub(crate) fn encrypted_by(&mut self, dictionary: ObjectId) {
        self.entries
            .insert(b"Encrypt", ObjectVariant::Reference(dictionary));
    }

    /// The entries for a file whose highest object number is `highest_number`.
    pub(crate) fn finish(mut self, highest_number: u32) -> Dictionary {
        let size = i64::from(highest_number).saturating_add(1);
        self.entries.insert(b"Size", ObjectVariant::Integer(size));
        self.entries
    }
}
