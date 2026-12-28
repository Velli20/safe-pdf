//! Changes to the named destinations of an existing document.

use std::{
    collections::{BTreeMap, btree_map::Entry},
    sync::Arc,
};

use pdf_annotation_core::pdf_data::ExplicitDestination;
use pdf_document::search_tree_reader::SearchTreeReader;
use pdf_object_reader::{dictionary::Dictionary, object_variant::ObjectVariant};
use pdf_object_writer::{ByteString, ObjectStore};

use crate::{
    destination::NamedDestination,
    edited_document::EditedDocument,
    error::{WriteError, WriteResult},
    search_tree::{KeyedValue, SearchTree},
};

/// The destinations of a document that links can name.
#[derive(Clone)]
pub(crate) struct EditedDestinations {
    /// The destinations by name. Those the document had are kept as they are stored, which is
    /// often not as objects of their own.
    entries: BTreeMap<Vec<u8>, ObjectVariant>,
}

impl EditedDestinations {
    /// Reads the destinations of `document`. What is damaged is left out.
    ///
    /// # Errors
    /// Fails when the catalog cannot be read.
    pub(crate) fn read(document: &EditedDocument) -> WriteResult<Self> {
        let names = document.catalog_names()?;
        let reader = document.reader();
        let mut entries = BTreeMap::new();
        for pair in SearchTreeReader::new(&reader).read(names.get(b"Dests")) {
            if let Ok(name) = reader.read::<Arc<[u8]>>(&pair.key) {
                entries.insert(name.to_vec(), pair.value);
            }
        }
        Ok(Self { entries })
    }

    /// Adds `destination` under `name`.
    ///
    /// # Errors
    /// Fails when another destination has the name or no object numbers are left.
    pub(crate) fn add(
        &mut self,
        name: &str,
        destination: ExplicitDestination,
        objects: &mut ObjectStore,
    ) -> WriteResult<()> {
        let Entry::Vacant(entry) = self.entries.entry(name.as_bytes().to_vec()) else {
            return Err(WriteError::DestinationNameTaken(name.to_owned()));
        };
        let destination = objects.add(&NamedDestination(destination))?;
        entry.insert(ObjectVariant::Reference(destination.id()));
        Ok(())
    }

    /// The destinations with their names.
    pub(crate) fn iter(&self) -> impl Iterator<Item = (&Vec<u8>, &ObjectVariant)> {
        self.entries.iter()
    }

    /// Keeps the destinations for which `keep` returns `true`, and tells whether some were not.
    pub(crate) fn retain(&mut self, keep: impl Fn(&ObjectVariant) -> bool) -> bool {
        let count = self.entries.len();
        self.entries.retain(|_, destination| keep(destination));
        self.entries.len() < count
    }

    /// Makes these the destinations of `document`.
    ///
    /// # Errors
    /// Fails when the catalog cannot be read or no object numbers are left.
    pub(crate) fn write(&self, document: &mut EditedDocument) -> WriteResult<()> {
        let values = self
            .entries
            .iter()
            .map(|(name, destination)| KeyedValue {
                key: ByteString(name),
                value: destination.clone(),
            })
            .collect();
        let tree = document.assets.objects.add(&SearchTree { values })?;
        let mut names = document.catalog_names()?;
        names.insert(b"Dests", ObjectVariant::Reference(tree.id()));
        document.edit_catalog(|catalog| {
            catalog.insert(b"Names", ObjectVariant::Dictionary(names));
        })
    }
}

impl EditedDocument {
    /// The name trees of the catalog, by what they name.
    fn catalog_names(&self) -> WriteResult<Dictionary> {
        let catalog = self.catalog()?;
        let names = self.reader().lenient(&catalog, b"Names");
        Ok(names.unwrap_or_default())
    }
}
