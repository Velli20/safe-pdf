//! Standard fonts, which viewers supply.

use pdf_font::{PdfFontSpec, Standard14Font, simple_font_spec::SimpleFontSpec};
use pdf_object_reader::{
    EmptySource, ObjectReader, dictionary::Dictionary, object_variant::ObjectVariant,
};

use crate::{
    error::WriteResult,
    object_store::ObjectStore,
    object_write_error::ObjectWriteResult,
    resource_builder::{Resource, ResourceCategory},
    to_pdf_object::ToPdfObject,
};

/// A standard font for Western text, which is not embedded.
#[derive(Debug, Clone, Copy)]
pub(crate) struct StandardFont(pub(crate) Standard14Font);

impl StandardFont {
    /// The font dictionary.
    fn dictionary(self) -> ObjectVariant {
        let name = self.0.to_string();
        ObjectVariant::Dictionary(Dictionary::from_entries([
            (b"Type", ObjectVariant::name_from_bytes(b"Font")),
            (b"Subtype", ObjectVariant::name_from_bytes(b"Type1")),
            (b"BaseFont", ObjectVariant::name_from_bytes(name.as_bytes())),
            (
                b"Encoding",
                ObjectVariant::name_from_bytes(b"WinAnsiEncoding"),
            ),
        ]))
    }

    /// The font as it is read back.
    ///
    /// # Errors
    /// Does not fail in practice, since the dictionary is a valid one.
    pub(crate) fn spec(self) -> WriteResult<PdfFontSpec> {
        let reader = ObjectReader::new(EmptySource);
        let spec: SimpleFontSpec = reader.read(&self.dictionary())?;
        Ok(PdfFontSpec::Simple(spec))
    }
}

impl Resource for StandardFont {
    const CATEGORY: ResourceCategory = ResourceCategory::Font;
}

impl ToPdfObject for StandardFont {
    fn to_pdf_object(&self, _objects: &mut ObjectStore) -> ObjectWriteResult<ObjectVariant> {
        Ok(self.dictionary())
    }
}
