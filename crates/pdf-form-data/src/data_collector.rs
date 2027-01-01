//! Limits on form data that is read.

use crate::{
    error::{FormDataError, FormDataResult},
    form_data::{FormData, FormDataField, FormDataValue},
};

/// The most fields and groups that are read.
pub(crate) const MAX_NODES: usize = 100_000;
/// The most bytes that the names and values together have. Names repeat those of the groups
/// they are in, so they can be much longer than the file.
const MAX_TEXT_BYTES: usize = 64 * 1024 * 1024;
/// The most parts of a name.
pub(crate) const MAX_NAME_PARTS: usize = 64;

/// Collects the fields that are read, up to the limits.
#[derive(Default)]
pub(crate) struct DataCollector {
    /// The data.
    pub(crate) data: FormData,
    /// The number of fields and groups reached.
    nodes: usize,
    /// The number of bytes in the names and values.
    text_bytes: usize,
}

impl DataCollector {
    /// The full name of the field or group `name` in `group`, which is empty for none.
    ///
    /// # Errors
    /// Fails when there are too many of them, or their names are too long.
    pub(crate) fn enter(&mut self, group: &str, name: &str) -> FormDataResult<String> {
        self.nodes = self.nodes.saturating_add(1);
        if self.nodes > MAX_NODES {
            return Err(FormDataError::TooLarge);
        }
        let full_name = match (group, name) {
            ("", name) | (name, "") => name.to_owned(),
            (group, name) => format!("{group}.{name}"),
        };
        self.count(full_name.len())?;
        Ok(full_name)
    }

    /// Adds the field `name` with `value`, unless it has no name.
    ///
    /// # Errors
    /// Fails when the values are too long.
    pub(crate) fn add(&mut self, name: String, value: FormDataValue) -> FormDataResult<()> {
        let lengths = value.texts().iter().map(String::len);
        self.count(lengths.fold(0, usize::saturating_add))?;
        // Empty texts take up memory as well.
        self.count(value.texts().len().saturating_mul(size_of::<String>()))?;
        if !name.is_empty() {
            self.data.fields.push(FormDataField { name, value });
        }
        Ok(())
    }

    /// Counts `length` more bytes of text.
    fn count(&mut self, length: usize) -> FormDataResult<()> {
        self.text_bytes = self.text_bytes.saturating_add(length);
        if self.text_bytes > MAX_TEXT_BYTES {
            return Err(FormDataError::TooLarge);
        }
        Ok(())
    }
}
