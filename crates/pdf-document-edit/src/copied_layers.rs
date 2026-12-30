//! The layers that the content of copied pages is on.

use pdf_object_reader::{
    ObjectReader, dictionary::Dictionary, object_id::ObjectId, object_variant::ObjectVariant,
    pdf_array::PdfArray, pdf_name::PdfName,
};
use pdf_optional_content::{
    OptionalContentBaseState, OptionalContentGroupId, OptionalContentProperties,
    OptionalContentState,
};

use crate::{
    edited_objects::EditedObjects, error::DocumentEditResult, object_copier::ObjectCopier,
    object_editor::ObjectEditor,
};

/// The layers a document declares.
struct DeclaredLayers {
    /// The entries of the properties.
    entries: Dictionary,
    /// The entries of the default configuration.
    configuration: Dictionary,
    /// What the entries say about which layers are shown.
    properties: OptionalContentProperties,
}

impl DeclaredLayers {
    /// Reads the layers of the document with the entries `catalog`. One without layers has empty
    /// properties.
    fn read(catalog: &Dictionary, reader: &ObjectReader<EditedObjects<'_>>) -> Self {
        let entries: Dictionary = reader.lenient(catalog, b"OCProperties").unwrap_or_default();
        let configuration = reader.lenient(&entries, b"D").unwrap_or_default();
        let properties = reader.lenient(catalog, b"OCProperties").unwrap_or_default();
        Self {
            entries,
            configuration,
            properties,
        }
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
pub struct CopiedLayers {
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
    pub fn find(source: EditedObjects<'_>, copier: &ObjectCopier<'_>) -> DocumentEditResult<Self> {
        let reader = source.reader();
        let declared = DeclaredLayers::read(&source.catalog()?, &reader);
        let state = OptionalContentState::from_properties(&declared.properties);
        let listed: Option<PdfArray> = reader.lenient(&declared.entries, b"OCGs");
        let layers: Vec<_> = listed
            .into_iter()
            .flatten()
            .filter_map(|layer| match layer {
                ObjectVariant::Reference(layer) => Some(CopiedLayer {
                    source: layer,
                    target: copier.copy_of(layer)?,
                    is_hidden: !state.group_visible(&OptionalContentGroupId::Object {
                        number: layer.number(),
                    }),
                }),
                _ => None,
            })
            .collect();

        let mut usages: Vec<Dictionary> = Vec::new();
        let usage_entries: Option<PdfArray> = reader.lenient(&declared.configuration, b"AS");
        for usage in usage_entries.into_iter().flatten() {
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
    pub fn write(self, document: &mut ObjectEditor<'_>) -> DocumentEditResult<()> {
        if self.layers.is_empty() {
            return Ok(());
        }
        let reader = document.reader();
        let DeclaredLayers {
            mut entries,
            mut configuration,
            properties,
        } = DeclaredLayers::read(&document.objects().catalog()?, &reader);
        let hides_others =
            properties.default_configuration.base_state == OptionalContentBaseState::Off;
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
