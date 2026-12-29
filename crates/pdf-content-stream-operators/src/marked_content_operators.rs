use pdf_object_reader::{Dictionary, ReadResult, object_variant::ObjectVariant, pdf_name::PdfName};

use crate::OperandContext;

/// The property list operand of a marked-content operator.
#[derive(Debug, Clone, PartialEq)]
pub enum MarkedContentProperties {
    /// The name of an entry in the `/Properties` subdictionary of the current resources.
    Named(PdfName),
    /// A dictionary written in the content stream itself, such as `<</MCID 0>>`.
    Inline(Dictionary),
}

/// Begins a marked-content sequence with an associated property list.
/// The property list can be either a name (referring to an entry in the Properties subdictionary
/// of the current resource dictionary) or an inline dictionary.
#[derive(Debug, Clone, PartialEq)]
pub struct BeginMarkedContentWithProps {
    /// The tag indicating the role or nature of the marked-content sequence.
    tag: PdfName,
    /// The property list, or `None` when the operand is neither a name nor a dictionary.
    properties: Option<MarkedContentProperties>,
}

impl BeginMarkedContentWithProps {
    pub fn new(tag: PdfName, properties: Option<MarkedContentProperties>) -> Self {
        Self { tag, properties }
    }

    /// Reads the operator from its operands.
    pub(crate) fn read(operands: &mut OperandContext<'_, '_>) -> ReadResult<Self> {
        let tag = operands.at(0)?;
        let properties = match operands.array().get(1) {
            Some(ObjectVariant::String(_)) => Some(MarkedContentProperties::Named(operands.at(1)?)),
            Some(ObjectVariant::Dictionary(dictionary)) => {
                Some(MarkedContentProperties::Inline(dictionary.clone()))
            }
            _ => None,
        };
        Ok(Self::new(tag, properties))
    }

    /// The tag indicating the role or nature of the marked-content sequence.
    pub fn tag(&self) -> &[u8] {
        self.tag.as_bytes()
    }

    /// The name of the property list in the `/Properties` resource subdictionary, or `None`
    /// when the property list is an inline dictionary.
    pub fn properties(&self) -> Option<&[u8]> {
        match &self.properties {
            Some(MarkedContentProperties::Named(name)) => Some(name.as_bytes()),
            Some(MarkedContentProperties::Inline(_)) | None => None,
        }
    }

    /// The property list as written, or `None` when the operand was neither a name nor a
    /// dictionary.
    pub fn property_list(&self) -> Option<&MarkedContentProperties> {
        self.properties.as_ref()
    }

    /// The property list, as [`Self::property_list`], for changing it.
    pub fn property_list_mut(&mut self) -> Option<&mut MarkedContentProperties> {
        self.properties.as_mut()
    }
}
