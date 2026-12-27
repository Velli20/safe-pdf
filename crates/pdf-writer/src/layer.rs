//! Optional-content layers.

use pdf_object_reader::object_variant::ObjectVariant;

use crate::{
    dictionary_encoder::DictionaryEncoder,
    error::WriteResult,
    object_ref::ObjectRef,
    object_store::ObjectStore,
    object_write_error::ObjectWriteResult,
    resource_builder::{Resource, ResourceCategory},
    to_pdf_object::{TextString, ToPdfObject},
};

/// The name of the only configuration, which PDF/A requires.
const CONFIGURATION_NAME: &str = "Default";

/// A layer the reader can show or hide.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Layer {
    /// The name shown to the reader.
    pub name: String,
    /// Whether the layer is shown when the document opens.
    pub visible: bool,
    /// Whether the layer is printed.
    pub printed: bool,
}

/// The layers of a document, in the order they are listed to the reader.
#[derive(Debug, Clone, Default)]
pub(crate) struct OptionalContent {
    /// The layers.
    layers: Vec<ListedLayer>,
    /// Whether to leave out what makes viewers print layers by their print state, when that
    /// is the same as what is shown.
    pub(crate) omits_print_states: bool,
}

/// A layer of a document.
#[derive(Debug, Clone, Copy)]
struct ListedLayer {
    /// The layer's object.
    reference: ObjectRef<Layer>,
    /// Whether the layer is shown when the document opens.
    visible: bool,
    /// Whether the layer is printed.
    printed: bool,
}

impl OptionalContent {
    /// Writes `layer` and lists it below the existing ones.
    ///
    /// # Errors
    /// Fails when the document has no object numbers left.
    pub(crate) fn add(
        &mut self,
        layer: &Layer,
        objects: &mut ObjectStore,
    ) -> WriteResult<ObjectRef<Layer>> {
        let reference = objects.add(layer)?;
        self.layers.push(ListedLayer {
            reference,
            visible: layer.visible,
            printed: layer.printed,
        });
        Ok(reference)
    }

    /// Whether the document has no layers.
    #[must_use]
    pub(crate) fn is_empty(&self) -> bool {
        self.layers.is_empty()
    }
}

impl ToPdfObject for OptionalContent {
    fn to_pdf_object(&self, objects: &mut ObjectStore) -> ObjectWriteResult<ObjectVariant> {
        let all: Vec<_> = self.layers.iter().map(|layer| layer.reference).collect();
        let hidden: Vec<_> = self
            .layers
            .iter()
            .filter(|layer| !layer.visible)
            .map(|layer| layer.reference)
            .collect();

        // Printing follows each layer's print state instead of what is shown.
        let mut printing = DictionaryEncoder::new(objects);
        printing.name(b"Event", b"Print");
        let print_category = vec![ObjectVariant::name_from_bytes(b"Print")];
        printing.object(b"Category", ObjectVariant::Array(print_category.into()));
        printing.entry(b"OCGs", all.as_slice())?;
        let printing = printing.finish();

        let prints_as_shown = self
            .layers
            .iter()
            .all(|layer| layer.visible == layer.printed);

        let mut configuration = DictionaryEncoder::new(objects);
        configuration.entry(b"Name", &TextString(CONFIGURATION_NAME))?;
        configuration.entry(b"Order", all.as_slice())?;
        configuration.entry(b"OFF", hidden.as_slice())?;
        if !(self.omits_print_states && prints_as_shown) {
            configuration.object(b"AS", ObjectVariant::Array(vec![printing].into()));
        }
        let configuration = configuration.finish();

        let mut dictionary = DictionaryEncoder::new(objects);
        dictionary.entry(b"OCGs", all.as_slice())?;
        dictionary.object(b"D", configuration);
        Ok(dictionary.finish())
    }
}

impl Resource for Layer {
    const CATEGORY: ResourceCategory = ResourceCategory::Properties;
}

impl ToPdfObject for Layer {
    fn to_pdf_object(&self, objects: &mut ObjectStore) -> ObjectWriteResult<ObjectVariant> {
        let mut print = DictionaryEncoder::new(objects);
        print.name(b"PrintState", if self.printed { b"ON" } else { b"OFF" });
        let print = print.finish();
        let mut usage = DictionaryEncoder::new(objects);
        usage.object(b"Print", print);
        let usage = usage.finish();

        let mut dictionary = DictionaryEncoder::new(objects);
        dictionary.name(b"Type", b"OCG");
        dictionary.entry(b"Name", &TextString(&self.name))?;
        dictionary.object(b"Usage", usage);
        Ok(dictionary.finish())
    }
}
