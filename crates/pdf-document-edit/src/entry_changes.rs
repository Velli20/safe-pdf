//! Differences between dictionaries.

use std::collections::BTreeMap;

use pdf_object_reader::{dictionary::Dictionary, object_variant::ObjectVariant, pdf_name::PdfName};

/// The entries in which one encoding of a value differs from another.
///
/// Applied to the dictionary the value was read from, they leave alone what the value does
/// not represent and what stayed the same.
#[derive(Debug, Default)]
pub struct EntryChanges {
    /// The changed entries; `None` removes one.
    entries: BTreeMap<PdfName, Option<ObjectVariant>>,
}

impl EntryChanges {
    /// The changes that turn `before` into `after`.
    pub fn between(before: &Dictionary, after: &Dictionary) -> Self {
        let removed = before
            .keys()
            .filter(|key| after.get(key).is_none())
            .map(|key| (PdfName::from_bytes(key), None));
        let set = after
            .iter()
            .filter(|(key, value)| before.get(key) != Some(value))
            .map(|(key, value)| (PdfName::from_bytes(key), Some(value.clone())));
        Self {
            entries: removed.chain(set).collect(),
        }
    }

    /// Sets the entry `key` to `value`, or removes it without one, whatever was to become of
    /// it before.
    pub fn put(&mut self, key: &[u8], value: Option<ObjectVariant>) {
        self.entries.insert(PdfName::from_bytes(key), value);
    }

    /// Adds the changes in `other`, which win over these.
    pub fn merge(&mut self, other: Self) {
        self.entries.extend(other.entries);
    }

    /// The keys of the changed entries.
    pub fn keys(&self) -> impl Iterator<Item = &[u8]> {
        self.entries.keys().map(PdfName::as_bytes)
    }

    /// Whether nothing changes.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Makes the changes in `dictionary`.
    pub fn apply(self, dictionary: &mut Dictionary) {
        for (key, value) in self.entries {
            match value {
                Some(value) => dictionary.insert(key, value),
                None => dictionary.take(key.as_bytes()),
            };
        }
    }
}
