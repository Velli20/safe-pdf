//! Signature dictionaries, with the space a signature is written into after the rest of the file is complete.

use std::{io::Write, ops::Range};

use pdf_object_reader::{dictionary::Dictionary, object_id::ObjectId};
use pdf_object_writer::ObjectSerializer;

use crate::{
    error::{WriteError, WriteResult},
    signature::Signer,
};

/// The bytes a `/ByteRange` array takes, whatever its offsets are: brackets, a zero and three
/// numbers of up to 20 digits, with spaces between them.
const BYTE_RANGE_LEN: usize = 66;

/// A signature dictionary to write before the signature is known.
pub(crate) struct SignatureObject<'a> {
    /// The object it is written as.
    pub(crate) id: ObjectId,
    /// The entries other than `/ByteRange` and `/Contents`.
    pub(crate) dictionary: &'a Dictionary,
    /// The most bytes the signature may take.
    pub(crate) reserved_len: usize,
}

impl SignatureObject<'_> {
    /// Appends the object to `output`, with spaces for `/ByteRange` and zeros for `/Contents`,
    /// and returns where in `output` they are.
    ///
    /// # Errors
    /// Fails for a value PDF cannot represent.
    pub(crate) fn write(&self, output: &mut Vec<u8>) -> WriteResult<SignaturePlaceholder> {
        let digits_len = self
            .reserved_len
            .checked_mul(2)
            .ok_or(WriteError::FileTooLarge)?;
        let mut serializer = ObjectSerializer::new(output);
        serializer.begin_indirect_object(self.id)?;
        serializer.begin_dictionary();
        serializer.write_entries(self.dictionary.iter())?;
        serializer.write_name(b"ByteRange")?;
        let byte_range = Padding {
            byte: b' ',
            len: BYTE_RANGE_LEN,
        }
        .append_to(output)?;
        ObjectSerializer::new(output).write_name(b"Contents")?;
        output.push(b'<');
        let digits = Padding {
            byte: b'0',
            len: digits_len,
        }
        .append_to(output)?;
        output.push(b'>');
        let mut serializer = ObjectSerializer::new(output);
        serializer.end_dictionary();
        serializer.end_indirect_object();
        Ok(SignaturePlaceholder { byte_range, digits })
    }
}

/// Bytes that keep a place until its content is known.
struct Padding {
    /// The byte to repeat.
    byte: u8,
    /// How often.
    len: usize,
}

impl Padding {
    /// Appends the bytes to `output` and returns where they are.
    fn append_to(&self, output: &mut Vec<u8>) -> WriteResult<Range<usize>> {
        let start = output.len();
        let end = start
            .checked_add(self.len)
            .ok_or(WriteError::FileTooLarge)?;
        output.resize(end, self.byte);
        Ok(start..end)
    }
}

/// Where an assembled file has room for its signature.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SignaturePlaceholder {
    /// The `/ByteRange` array, with the spaces that pad it.
    byte_range: Range<usize>,
    /// The digits of the hexadecimal `/Contents` string. They and the angle brackets around
    /// them are the only part of the file that is not signed.
    digits: Range<usize>,
}

impl SignaturePlaceholder {
    /// The placeholder in a file that has `preceding_len` more bytes before it.
    pub(crate) fn moved_by(self, preceding_len: usize) -> WriteResult<Self> {
        let moved = |range: Range<usize>| {
            let start = range.start.checked_add(preceding_len)?;
            Some(start..range.end.checked_add(preceding_len)?)
        };
        moved(self.byte_range)
            .zip(moved(self.digits))
            .map(|(byte_range, digits)| Self { byte_range, digits })
            .ok_or(WriteError::FileTooLarge)
    }

    /// Writes the `/ByteRange` array into `file`. It is signed itself, so it has to be complete
    /// before the file is signed.
    fn state_range(&self, file: &mut [u8]) -> WriteResult<()> {
        let Range { start, end } = self.gap();
        let len_after = file.len().saturating_sub(end);
        let byte_range = format!("[0 {start} {end} {len_after}]");
        let mut target = file
            .get_mut(self.byte_range.clone())
            .ok_or(WriteError::FileTooLarge)?;
        write!(target, "{byte_range:<BYTE_RANGE_LEN$}")?;
        Ok(())
    }

    /// The part of the file that is not signed.
    fn gap(&self) -> Range<usize> {
        self.digits.start.saturating_sub(1)..self.digits.end.saturating_add(1)
    }
}

/// A complete file that only lacks its signature.
///
/// The host signs [`Self::signed_ranges`], which can take as long as it needs, and
/// [`Self::finish`] puts the signature into the file. The file must not change in between.
#[derive(Debug, Clone)]
pub struct PreparedSignature {
    /// The file, with zeros in the place of the signature.
    file: Vec<u8>,
    /// Where the signature goes.
    placeholder: SignaturePlaceholder,
}

impl PreparedSignature {
    /// Prepares `file`, which has room for a signature at `placeholder`.
    pub(crate) fn new(mut file: Vec<u8>, placeholder: SignaturePlaceholder) -> WriteResult<Self> {
        placeholder.state_range(&mut file)?;
        Ok(Self { file, placeholder })
    }

    /// The parts of the file before and after the signature. The digest is taken over both, one
    /// after the other.
    #[must_use]
    pub fn signed_ranges(&self) -> [&[u8]; 2] {
        let Range { start, end } = self.placeholder.gap();
        let before = self.file.get(..start).unwrap_or_default();
        let after = self.file.get(end..).unwrap_or_default();
        [before, after]
    }

    /// Writes the signature, a DER-encoded CMS container, into the file and returns the file.
    ///
    /// # Errors
    /// Fails when it is longer than the space that was reserved.
    pub fn finish(mut self, container: &[u8]) -> WriteResult<Vec<u8>> {
        let reserved = self.placeholder.digits.len() / 2;
        if container.len() > reserved {
            return Err(WriteError::SignatureTooLong {
                reserved,
                actual: container.len(),
            });
        }
        // The zeros after the signature stay: its own encoding states where it ends.
        let mut digits = self
            .file
            .get_mut(self.placeholder.digits.clone())
            .ok_or(WriteError::FileTooLarge)?;
        for byte in container {
            write!(digits, "{byte:02X}")?;
        }
        Ok(self.file)
    }

    /// Has `signer` sign the file, and returns it.
    pub(crate) fn sign(self, signer: &dyn Signer) -> WriteResult<Vec<u8>> {
        let container = signer
            .sign(self.signed_ranges())
            .map_err(WriteError::Signing)?;
        self.finish(&container)
    }
}
