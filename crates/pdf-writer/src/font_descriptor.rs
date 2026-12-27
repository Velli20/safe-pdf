//! Font descriptors.

use pdf_font::flags::FontFlags;
use pdf_font_subset::SubsetFormat;
use pdf_graphics::rect::Rect;
use pdf_object_reader::object_variant::ObjectVariant;
use read_fonts::TableProvider;

use crate::{
    dictionary_encoder::DictionaryEncoder, error::WriteError, font_program::FontProgram,
    font_subset::FontFile, object_ref::ObjectRef, object_store::ObjectStore,
    object_write_error::ObjectWriteResult, to_pdf_object::ToPdfObject,
};

/// The weight class of a regular font.
const REGULAR_WEIGHT: u16 = 400;

/// The metrics and style of an embedded font.
pub(crate) struct FontDescriptor<'a> {
    /// The PostScript name with the subset tag.
    pub(crate) name: &'a str,
    /// The program the metrics are read from.
    pub(crate) program: &'a FontProgram,
    /// The format of the embedded program.
    pub(crate) format: SubsetFormat,
    /// The embedded program.
    pub(crate) file: ObjectRef<FontFile<'a>>,
}

impl FontDescriptor<'_> {
    /// The angle of the font's vertical strokes, in degrees counterclockwise.
    fn italic_angle(&self) -> f32 {
        let post = self.program.parsed().tables.post();
        post.map_or(0.0, |post| post.italic_angle().to_f32())
    }

    /// The style flags. Every font counts as symbolic, since its codes are not characters.
    fn flags(&self) -> FontFlags {
        let tables = &self.program.parsed().tables;
        let mut flags = FontFlags::SYMBOLIC;
        flags.set(
            FontFlags::FIXED_PITCH,
            tables.post().is_ok_and(|post| post.is_fixed_pitch() != 0),
        );
        flags.set(FontFlags::ITALIC, self.italic_angle() != 0.0);
        if let Ok(os2) = tables.os2() {
            let [family_class, _] = os2.s_family_class().to_be_bytes();
            flags.set(FontFlags::SERIF, matches!(family_class, 1..=5 | 7));
            flags.set(FontFlags::SCRIPT, family_class == 10);
        }
        flags
    }

    /// The width of vertical stems, estimated from the weight because OpenType fonts do not
    /// declare it.
    fn stem_width(&self) -> f32 {
        let os2 = self.program.parsed().tables.os2();
        let weight = os2.map_or(REGULAR_WEIGHT, |os2| os2.us_weight_class());
        50.0 + (f32::from(weight) / 65.0).powi(2)
    }
}

impl ToPdfObject for FontDescriptor<'_> {
    fn to_pdf_object(&self, objects: &mut ObjectStore) -> ObjectWriteResult<ObjectVariant> {
        let tables = &self.program.parsed().tables;
        let malformed = |error: read_fonts::ReadError| WriteError::MalformedFont(error.to_string());
        let head = tables.head().map_err(malformed)?;
        let hhea = tables.hhea().map_err(malformed)?;
        let ascent = hhea.ascender().to_i16();
        let cap_height = tables.os2().ok().and_then(|os2| os2.s_cap_height());
        let bounds = Rect {
            left: self.program.to_glyph_space(head.x_min()),
            top: self.program.to_glyph_space(head.y_min()),
            right: self.program.to_glyph_space(head.x_max()),
            bottom: self.program.to_glyph_space(head.y_max()),
        };

        let mut dictionary = DictionaryEncoder::new(objects);
        dictionary.name(b"Type", b"FontDescriptor");
        dictionary.name(b"FontName", self.name.as_bytes());
        dictionary.entry(b"Flags", &i64::from(self.flags().bits()))?;
        dictionary.entry(b"FontBBox", &bounds)?;
        dictionary.entry(b"ItalicAngle", &self.italic_angle())?;
        dictionary.entry(b"Ascent", &self.program.to_glyph_space(ascent))?;
        dictionary.entry(
            b"Descent",
            &self.program.to_glyph_space(hhea.descender().to_i16()),
        )?;
        dictionary.entry(
            b"CapHeight",
            &self.program.to_glyph_space(cap_height.unwrap_or(ascent)),
        )?;
        dictionary.entry(b"StemV", &self.stem_width().round())?;
        let file_key: &[u8] = match self.format {
            SubsetFormat::TrueType => b"FontFile2",
            SubsetFormat::Cff => b"FontFile3",
        };
        dictionary.entry(file_key, &self.file)?;
        Ok(dictionary.finish())
    }
}
