//! Standard fonts, which viewers supply.

use pdf_font::{PdfFontSpec, Standard14Font, simple_font_spec::SimpleFontSpec};
use pdf_object_reader::{
    EmptySource, ObjectReader, dictionary::Dictionary, object_variant::ObjectVariant,
};
use pdf_object_writer::{ObjectStore, ObjectWriteResult, ToPdfObject};

use crate::error::FontEmbeddingResult;

/// A standard font for Western text, which is not embedded.
#[derive(Debug, Clone, Copy)]
pub struct StandardFont(pub Standard14Font);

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
    pub fn spec(self) -> FontEmbeddingResult<PdfFontSpec> {
        let reader = ObjectReader::new(EmptySource);
        let spec: SimpleFontSpec = reader.read(&self.dictionary())?;
        Ok(PdfFontSpec::Simple(spec))
    }
}

impl ToPdfObject for StandardFont {
    fn to_pdf_object(&self, _objects: &mut ObjectStore) -> ObjectWriteResult<ObjectVariant> {
        Ok(self.dictionary())
    }
}
