//! The layers that the content of copied pages is on.

use pdf_object_reader::{
    ObjectReader, dictionary::Dictionary, object_id::ObjectId, object_variant::ObjectVariant,
    pdf_array::PdfArray, pdf_name::PdfName,
};

use crate::{
    edited_document::EditedDocument, edited_objects::EditedObjects, error::WriteResult,
    object_copier::ObjectCopier,
};

/// The layers of a document with how they are shown when it opens.
struct LayerProperties {
    /// The entries of the properties.
    entries: Dictionary,
    /// The entries of the default configuration.
    configuration: Dictionary,
    /// Whether layers that the configuration does not name are hidden.
    hides_others: bool,
}

impl LayerProperties {
    /// Reads the layers of the document with the entries `catalog`. One without layers has empty
    /// properties.
    fn read(catalog: &Dictionary, reader: &ObjectReader<EditedObjects<'_>>) -> Self {
        let entries: Dictionary = reader.lenient(catalog, b"OCProperties").unwrap_or_default();
        let configuration: Dictionary = reader.lenient(&entries, b"D").unwrap_or_default();
        let base: Option<PdfName> = reader.lenient(&configuration, b"BaseState");
        Self {
            entries,
            configuration,
            hides_others: base.is_some_and(|base| base.as_bytes() == b"OFF"),
        }
    }

    /// Whether `layer` is hidden.
    fn hides(&self, layer: ObjectId, reader: &ObjectReader<EditedObjects<'_>>) -> bool {
        let key: &[u8] = if self.hides_others { b"ON" } else { b"OFF" };
        let named: Option<PdfArray> = reader.lenient(&self.configuration, key);
        let is_named = named.is_some_and(|named| {
            let layer = ObjectVariant::Reference(layer);
            named.iter().any(|named| *named == layer)
        });
        is_named != self.hides_others
    }
}

/// A layer that was copied.
struct CopiedLayer {
    /// The original.
    source: ObjectId,
    /// The copy.
    target: ObjectId,
    /// Whether it is hidden when the document opens.
    is_hidden: bool,
}

/// The layers of another document that were copied with its pages.
pub(crate) struct CopiedLayers {
    /// The layers.
    layers: Vec<CopiedLayer>,
    /// What makes viewers show them by their use, such as printing. The layers named are the
    /// copies.
    usages: Vec<Dictionary>,
}

impl CopiedLayers {
    /// Finds the layers of `source` that `copier` has copied.
    ///
    /// # Errors
    /// Fails when the catalog cannot be read.
    pub(crate) fn find(source: &EditedDocument, copier: &ObjectCopier<'_>) -> WriteResult<Self> {
        let reader = source.reader();
        let properties = LayerProperties::read(&source.catalog()?, &reader);
        let listed: Option<PdfArray> = reader.lenient(&properties.entries, b"OCGs");
        let layers: Vec<_> = listed
            .into_iter()
            .flatten()
            .filter_map(|layer| match layer {
                ObjectVariant::Reference(layer) => Some(CopiedLayer {
                    source: layer,
                    target: copier.copy_of(layer)?,
                    is_hidden: properties.hides(layer, &reader),
                }),
                _ => None,
            })
            .collect();

        let mut usages: Vec<Dictionary> = Vec::new();
        let declared: Option<PdfArray> = reader.lenient(&properties.configuration, b"AS");
        for usage in declared.into_iter().flatten() {
            let Ok(mut usage) = reader.read::<Dictionary>(&usage) else {
                continue;
            };
            let affected: PdfArray = reader.lenient(&usage, b"OCGs").unwrap_or_default();
            let affected: PdfArray = layers
                .iter()
                .filter(|layer| {
                    let layer = ObjectVariant::Reference(layer.source);
                    affected.iter().any(|affected| *affected == layer)
                })
                .map(|layer| ObjectVariant::Reference(layer.target))
                .collect();
            let event: Option<PdfName> = reader.lenient(&usage, b"Event");
            let categories: Option<Vec<PdfName>> = reader.lenient(&usage, b"Category");
            let (Some(event), Some(categories)) = (event, categories) else {
                continue;
            };
            if affected.is_empty() {
                continue;
            }
            let categories = categories
                .iter()
                .map(|category| ObjectVariant::name_from_bytes(category.as_bytes()));
            usage = Dictionary::from_entries([
                (b"Event", ObjectVariant::name_from_bytes(event.as_bytes())),
                (b"Category", ObjectVariant::Array(categories.collect())),
                (b"OCGs", ObjectVariant::Array(affected)),
            ]);
            usages.push(usage);
        }
        Ok(Self { layers, usages })
    }

    /// Lists the layers in `document`, shown or hidden as they were.
    ///
    /// # Errors
    /// Fails when the catalog cannot be read.
    pub(crate) fn write(self, document: &mut EditedDocument) -> WriteResult<()> {
        if self.layers.is_empty() {
            return Ok(());
        }
        let reader = document.reader();
        let LayerProperties {
            mut entries,
            mut configuration,
            hides_others,
        } = LayerProperties::read(&document.catalog()?, &reader);
        let extend = |entries: &mut Dictionary, key: &[u8], added: Vec<ObjectVariant>| {
            if added.is_empty() {
                return;
            }
            let known: Option<PdfArray> = reader.lenient(entries, key);
            let all = known.into_iter().flatten().chain(added).collect();
            entries.insert(key, ObjectVariant::Array(all));
        };
        let all: Vec<_> = self
            .layers
            .iter()
            .map(|layer| ObjectVariant::Reference(layer.target))
            .collect();
        let exceptions = self
            .layers
            .iter()
            .filter(|layer| layer.is_hidden != hides_others)
            .map(|layer| ObjectVariant::Reference(layer.target))
            .collect();
        let usages = self.usages.into_iter().map(ObjectVariant::Dictionary);

        extend(&mut entries, b"OCGs", all.clone());
        extend(&mut configuration, b"Order", all);
        let exception_key: &[u8] = if hides_others { b"ON" } else { b"OFF" };
        extend(&mut configuration, exception_key, exceptions);
        extend(&mut configuration, b"AS", usages.collect());
        drop(reader);
        entries.insert(b"D", ObjectVariant::Dictionary(configuration));
        document.edit_catalog(|catalog| {
            catalog.insert(b"OCProperties", ObjectVariant::Dictionary(entries));
        })
    }
}
