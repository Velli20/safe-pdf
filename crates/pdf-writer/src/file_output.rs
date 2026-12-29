//! The bytes of a file revision.

use std::{io::Write, ops::Range};

use pdf_object_reader::{dictionary::Dictionary, object_id::ObjectId};
use pdf_object_writer::ObjectSerializer;

use crate::{
    error::{WriteError, WriteResult},
    save_options::PdfVersion,
    signature_placeholder::{BYTE_RANGE_LEN, SignaturePlaceholder},
};

/// The bytes of one revision, from its header or separator to its end-of-file marker.
pub(crate) struct FileOutput {
    /// The bytes so far.
    bytes: Vec<u8>,
    /// The length of the file before this revision.
    preceding_len: usize,
}

impl FileOutput {
    /// Starts a file of `version`. The comment after the version marks the file as binary for
    /// programs that transfer it.
    pub(crate) fn with_header(version: PdfVersion) -> Self {
        let header = match version {
            PdfVersion::V1_7 => b"%PDF-1.7\n%\xE2\xE3\xCF\xD3\n",
            PdfVersion::V2_0 => b"%PDF-2.0\n%\xE2\xE3\xCF\xD3\n",
        };
        Self {
            bytes: header.to_vec(),
            preceding_len: 0,
        }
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

    /// Writes the signature dictionary `dictionary` as an indirect object, and adds
    /// `/ByteRange` and a `/Contents` of `reserved_len` zero bytes. Returns where in the
    /// file they are.
    ///
    /// # Errors
    /// Fails for a value PDF cannot represent.
    pub(crate) fn write_signature(
        &mut self,
        id: ObjectId,
        dictionary: &Dictionary,
        reserved_len: usize,
    ) -> WriteResult<SignaturePlaceholder> {
        writeln!(self.bytes, "{} {} obj", id.number, id.generation)?;
        self.bytes.extend_from_slice(b"<<");
        let mut serializer = ObjectSerializer::new(&mut self.bytes);
        serializer.write_entries(dictionary.iter())?;
        serializer.write_name(b"ByteRange")?;
        let byte_range = self.fill(b' ', BYTE_RANGE_LEN)?;
        ObjectSerializer::new(&mut self.bytes).write_name(b"Contents")?;
        self.bytes.push(b'<');
        let digits_len = reserved_len
            .checked_mul(2)
            .ok_or(WriteError::FileTooLarge)?;
        let digits = self.fill(b'0', digits_len)?;
        self.bytes.extend_from_slice(b">>>\nendobj\n");
        SignaturePlaceholder { byte_range, digits }.moved_by(self.preceding_len)
    }

    /// Writes `len` times `byte` and returns where in this revision.
    fn fill(&mut self, byte: u8, len: usize) -> WriteResult<Range<usize>> {
        let start = self.bytes.len();
        let end = start.checked_add(len).ok_or(WriteError::FileTooLarge)?;
        self.bytes.resize(end, byte);
        Ok(start..end)
    }

    /// Ends the revision, whose cross-reference section is at `section_offset`, and returns
    /// its bytes.
    pub(crate) fn finish(mut self, section_offset: usize) -> WriteResult<Vec<u8>> {
        write!(self.bytes, "startxref\n{section_offset}\n%%EOF\n")?;
        Ok(self.bytes)
    }
}
