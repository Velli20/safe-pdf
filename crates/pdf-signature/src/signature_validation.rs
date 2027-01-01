//! What is found out about all signatures of a file.

use crate::signature_report::SignatureReport;

/// The signatures that a document has, and those that it had.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SignatureValidation {
    /// The signatures of the document as it is now, from the first to the last one.
    pub signatures: Vec<SignatureReport>,
    /// The signatures that were removed by later changes and are still in the file.
    pub removed: Vec<RemovedSignature>,
    /// Whether the whole file was searched for removed signatures. When this is `false`, there
    /// were too many to read all of them, and `removed` can lack some.
    pub is_history_complete: bool,
}

/// A signature that an earlier revision of the file has and the newest does not.
///
/// The document as it is now is not signed by it, however good the signature was.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemovedSignature {
    /// How it was removed.
    pub removal: SignatureRemoval,
    /// What the signature was. Its changes are never all permitted, since they include the
    /// removal.
    pub report: SignatureReport,
}

/// What became of a signature that was removed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SignatureRemoval {
    /// The document has no form any more.
    FormRemoved,
    /// The form has no field with the name any more.
    FieldRemoved,
    /// The field holds no signature any more.
    Cleared,
    /// The field holds another signature.
    Replaced,
}
