//! Conversion of values into entries of a dictionary.

use crate::{dictionary_encoder::DictionaryEncoder, error::ObjectWriteResult};

/// A value that is spread over entries of a dictionary that also holds others.
///
/// A value that is an object of its own implements [`ToPdfObject`](crate::ToPdfObject) instead.
pub trait ToPdfEntries {
    /// Adds the entries to `dictionary`.
    ///
    /// # Errors
    /// Fails when a value has no PDF representation.
    fn describe(&self, dictionary: &mut DictionaryEncoder<'_>) -> ObjectWriteResult<()>;
}
