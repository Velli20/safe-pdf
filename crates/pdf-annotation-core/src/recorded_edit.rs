//! What was asked for in edits of annotations and fields, so that they can be made in another session.

use serde::{Deserialize, Serialize};

use crate::commands::Operation;

/// The identities that the next new annotation and field get.
///
/// Undone creations do not give theirs back, so these depend on more than the edits that are left.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NextIdentities {
    /// That of the next annotation.
    pub annotation: u32,
    /// That of the next field.
    pub field: u32,
}

/// Accepted operations of one edit, in order.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RecordedOperations {
    /// The next identities before the first operation.
    pub identities: NextIdentities,
    /// The operations.
    pub operations: Vec<Operation>,
}
