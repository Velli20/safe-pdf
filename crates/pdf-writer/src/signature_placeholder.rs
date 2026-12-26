//! The space a signature is written into after the rest of the file is complete.

use std::{io::Write, ops::Range};

use crate::{
    error::{WriteError, WriteResult},
    signature::Signer,
};

/// The bytes a `/ByteRange` array takes, whatever its offsets are: brackets, a zero and three
/// numbers of up to 20 digits, with spaces between them.
pub(crate) const BYTE_RANGE_LEN: usize = 66;

/// Where an assembled file has room for its signature.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SignaturePlaceholder {
    /// The `/ByteRange` array, with the spaces that pad it.
    pub(crate) byte_range: Range<usize>,
    /// The digits of the hexadecimal `/Contents` string. They and the angle brackets around
    /// them are the only part of the file that is not signed.
    pub(crate) digits: Range<usize>,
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

    /// Signs `file` and writes the signature into it. The file's length does not change.
    ///
    /// # Errors
    /// Fails when the signer does, or returns more than it reserved.
    pub(crate) fn fill(&self, file: &mut [u8], signer: &dyn Signer) -> WriteResult<()> {
        let signed_before = self.digits.start.saturating_sub(1);
        let signed_after = self.digits.end.saturating_add(1);
        let len_after = file.len().saturating_sub(signed_after);

        // The array is signed itself, so it has to be complete first.
        let byte_range = format!("[0 {signed_before} {signed_after} {len_after}]");
        let mut target = file
            .get_mut(self.byte_range.clone())
            .ok_or(WriteError::FileTooLarge)?;
        write!(target, "{byte_range:<BYTE_RANGE_LEN$}")?;

        let before = file.get(..signed_before).ok_or(WriteError::FileTooLarge)?;
        let after = file.get(signed_after..).ok_or(WriteError::FileTooLarge)?;
        let signature = signer.sign([before, after]).map_err(WriteError::Signing)?;

        let reserved = self.digits.len() / 2;
        if signature.len() > reserved {
            return Err(WriteError::SignatureTooLong {
                reserved,
                actual: signature.len(),
            });
        }
        // The zeros after the signature stay: its own encoding states where it ends.
        let mut digits = file
            .get_mut(self.digits.clone())
            .ok_or(WriteError::FileTooLarge)?;
        for byte in signature {
            write!(digits, "{byte:02X}")?;
        }
        Ok(())
    }
}
