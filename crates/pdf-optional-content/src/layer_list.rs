//! The layers of a new document and the `/OCProperties` that declare them.

use pdf_object_reader::object_variant::ObjectVariant;
use pdf_object_writer::{
    DictionaryEncoder, ObjectRef, ObjectStore, ObjectWriteResult, TextString, ToPdfObject,
};

use crate::layer::Layer;

/// The name of the only configuration, which PDF/A requires.
const CONFIGURATION_NAME: &str = "Default";

/// When a document makes viewers print its layers by their print state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PrintStates {
    /// Always, so that hiding or showing a layer does not change what is printed.
    Always,
    /// Only when a layer is not printed as it is shown when the document opens.
    WhenDifferent,
}

/// The layers of a new document, in the order they are listed to the reader.
#[derive(Debug, Clone, Default)]
pub struct LayerList {
    /// The layers.
    layers: Vec<ListedLayer>,
}

/// A layer that has been written.
#[derive(Debug, Clone)]
struct ListedLayer {
    /// The layer's object.
    reference: ObjectRef<Layer>,
    /// The layer.
    layer: Layer,
}

impl LayerList {
    /// Writes `layer` and lists it below the existing ones.
    ///
    /// # Errors
    /// Fails when the document has no object numbers left.
    pub fn add(
        &mut self,
        layer: &Layer,
        objects: &mut ObjectStore,
    ) -> ObjectWriteResult<ObjectRef<Layer>> {
        let reference = objects.add(layer)?;
        self.layers.push(ListedLayer {
            reference,
            layer: layer.clone(),
        });
        Ok(reference)
    }

    /// The catalog's entry for the layers. `None` when there are none.
    #[must_use]
    pub fn into_properties(self, print_states: PrintStates) -> Option<LayerProperties> {
        if self.layers.is_empty() {
            return None;
        }
        Some(LayerProperties {
            layers: self.layers,
            print_states,
        })
    }
}

/// The `/OCProperties` of a new document.
#[derive(Debug, Clone)]
pub struct LayerProperties {
    /// The layers.
    layers: Vec<ListedLayer>,
    /// When layers are printed by their print state.
    print_states: PrintStates,
}

impl LayerProperties {
    /// The objects of all layers.
    fn references(&self) -> Vec<ObjectRef<Layer>> {
        self.layers.iter().map(|listed| listed.reference).collect()
    }

    /// The objects of the layers that are hidden when the document opens.
    fn hidden(&self) -> Vec<ObjectRef<Layer>> {
        self.layers
            .iter()
            .filter(|listed| !listed.layer.visible)
            .map(|listed| listed.reference)
            .collect()
    }

    /// Whether viewers are told to print layers by their print state.
    fn declares_print_states(&self) -> bool {
        match self.print_states {
            PrintStates::Always => true,
            PrintStates::WhenDifferent => self
                .layers
                .iter()
                .any(|listed| listed.layer.visible != listed.layer.printed),
        }
    }

    /// The configuration that applies when the document opens.
    fn configuration(&self, objects: &mut ObjectStore) -> ObjectWriteResult<ObjectVariant> {
        let print_usage = if self.declares_print_states() {
            Some(self.print_usage(objects)?)
        } else {
            None
        };
        let mut configuration = DictionaryEncoder::new(objects);
        configuration.entry(b"Name", &TextString(CONFIGURATION_NAME))?;
        configuration.entry(b"Order", self.references().as_slice())?;
        configuration.entry(b"OFF", self.hidden().as_slice())?;
        if let Some(print_usage) = print_usage {
            configuration.object(b"AS", ObjectVariant::Array(vec![print_usage].into()));
        }
        Ok(configuration.finish())
    }

    /// What makes printing follow the print state of each layer instead of what is shown.
    fn print_usage(&self, objects: &mut ObjectStore) -> ObjectWriteResult<ObjectVariant> {
        let category = vec![ObjectVariant::name_from_bytes(b"Print")];
        let mut usage = DictionaryEncoder::new(objects);
        usage.name(b"Event", b"Print");
        usage.object(b"Category", ObjectVariant::Array(category.into()));
        usage.entry(b"OCGs", self.references().as_slice())?;
        Ok(usage.finish())
    }
}

impl ToPdfObject for LayerProperties {
    fn to_pdf_object(&self, objects: &mut ObjectStore) -> ObjectWriteResult<ObjectVariant> {
        let configuration = self.configuration(objects)?;
        let mut dictionary = DictionaryEncoder::new(objects);
        dictionary.entry(b"OCGs", self.references().as_slice())?;
        dictionary.object(b"D", configuration);
        Ok(dictionary.finish())
    }
}
