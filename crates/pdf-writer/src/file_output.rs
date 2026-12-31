//! The bytes of a file revision.

use std::io::Write;

use pdf_object_writer::PdfVersion;

use crate::{
    error::{WriteError, WriteResult},
    signature_placeholder::{SignatureObject, SignaturePlaceholder},
};

/// The comment after the version, which marks the file as binary for programs that transfer it.
const BINARY_COMMENT: &[u8] = b"%\xE2\xE3\xCF\xD3\n";

/// The bytes of one revision, from its header or separator to its end-of-file marker.
pub(crate) struct FileOutput {
    /// The bytes so far.
    bytes: Vec<u8>,
    /// The length of the file before this revision.
    preceding_len: usize,
}

impl FileOutput {
    /// Starts a file of `version`.
    pub(crate) fn with_header(version: PdfVersion) -> WriteResult<Self> {
        let mut bytes = Vec::new();
        writeln!(bytes, "%PDF-{version}")?;
        bytes.extend_from_slice(BINARY_COMMENT);
        Ok(Self {
            bytes,
            preceding_len: 0,
        })
    }

    /// Starts a revision appended to the file `previous`, on a line of its own.
    pub(crate) fn following(previous: &[u8]) -> Self {
        let separator: &[u8] = match previous.last() {
            Some(b'\n' | b'\r') => b"",
            _ => b"\n",
        };
        Self {
            bytes: separator.to_vec(),
            preceding_len: previous.len(),
        }
    }

    /// The buffer to append to.
    pub(crate) fn buffer(&mut self) -> &mut Vec<u8> {
        &mut self.bytes
    }

    /// The position in the file of the next byte written.
    pub(crate) fn position(&self) -> WriteResult<usize> {
        self.preceding_len
            .checked_add(self.bytes.len())
            .ok_or(WriteError::FileTooLarge)
    }

    /// Writes `signature` and returns where in the file its space is.
    ///
    /// # Errors
    /// Fails for a value PDF cannot represent.
    pub(crate) fn write_signature(
        &mut self,
        signature: &SignatureObject<'_>,
    ) -> WriteResult<SignaturePlaceholder> {
        signature
            .write(&mut self.bytes)?
            .moved_by(self.preceding_len)
    }

    /// Ends the revision, whose cross-reference section is at `section_offset`, and returns
    /// its bytes.
    pub(crate) fn finish(mut self, section_offset: usize) -> WriteResult<Vec<u8>> {
        write!(self.bytes, "startxref\n{section_offset}\n%%EOF\n")?;
        Ok(self.bytes)
    }
}
