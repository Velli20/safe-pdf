//! The space a signature is written into after the rest of the file is complete.

use std::ops::Range;

use crate::{error::WriteResult, signature::Signer};

/// Where an assembled file has room for its signature.
#[derive(Debug, Clone, PartialEq, Eq)]
#[expect(dead_code, reason = "not implemented yet")]
pub struct SignaturePlaceholder {
    /// The digits of the `/ByteRange` array.
    pub byte_range: Range<usize>,
    /// The hexadecimal `/Contents` string with its angle brackets, the only part of the file
    /// that is not signed.
    pub contents: Range<usize>,
}

impl SignaturePlaceholder {
    /// Signs `file` and writes the signature into it. The file's length does not change.
    ///
    /// # Errors
    /// Fails when the signer does, or returns more than it reserved.
    #[expect(dead_code, reason = "not implemented yet")]
    #[expect(unused_variables, reason = "not implemented yet")]
    pub fn fill(&self, file: &mut [u8], signer: &dyn Signer) -> WriteResult<()> {
        todo!("write /ByteRange first, since it is signed, then sign and write /Contents")
    }
}
