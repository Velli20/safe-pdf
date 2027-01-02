//! Embedded fonts.

use std::{
    collections::{BTreeMap, HashMap, btree_map::Entry},
    sync::Arc,
};

use pdf_cmap::UnicodeSequence;
use pdf_font::{FontSource, GlyphId, Standard14Font};
use pdf_font_subset::SubsetFormat;
use pdf_object_reader::{
    dictionary::Dictionary, object_id::ObjectId, object_variant::ObjectVariant,
    pdf_string::PdfString, stream::StreamObject, string_kind::StringKind,
};
use pdf_object_writer::{
    DictionaryEncoder, ObjectRef, ObjectStore, ObjectWriteResult, ToPdfObject,
};
use rustybuzz::Direction;

use crate::{
    error::{FontEmbeddingError, FontEmbeddingResult},
    font_descriptor::FontDescriptor,
    font_file::FontFile,
    font_program::FontProgram,
    glyph_usage::GlyphUsage,
    glyphless_font::GlyphlessFont,
    shaped_text::ShapedText,
    standard_font::StandardFont,
    to_unicode_writer::ToUnicodeWriter,
};

/// A font embedded in the document as a Type 0 font, which can show every glyph of the
/// program.
#[derive(Clone)]
pub struct EmbeddedFont {
    /// The font program.
    program: Arc<FontProgram>,
    /// The glyphs drawn so far.
    usage: GlyphUsage,
}

/// A drawn glyph as content streams and font dictionaries refer to it.
pub(crate) struct UsedCode<'a> {
    /// The glyph.
    pub(crate) glyph: GlyphId,
    /// The code that shows the glyph.
    pub(crate) code: u16,
    /// The advance in thousandths of an em.
    pub(crate) width: f32,
    /// The text the glyph stands for.
    pub(crate) text: &'a UnicodeSequence,
}

impl EmbeddedFont {
    /// The font program.
    pub fn program(&self) -> &FontProgram {
        &self.program
    }

    /// The glyphs drawn so far.
    pub fn usage(&self) -> &GlyphUsage {
        &self.usage
    }

    /// Whether this has the program of `other`, and each glyph drawn with that was drawn with this
    /// too and stands for the same text.
    fn covers(&self, other: &Self) -> bool {
        let is_same_program =
            Arc::ptr_eq(&self.program, &other.program) || self.program.is_same(&other.program);
        let mut needed = other.usage.glyphs.iter();
        is_same_program && needed.all(|(glyph, text)| self.usage.glyphs.get(glyph) == Some(text))
    }

    /// The codes of the glyphs drawn so far, in ascending order.
    fn used_codes(&self) -> FontEmbeddingResult<Vec<UsedCode<'_>>> {
        let mut codes = self
            .usage
            .glyphs
            .iter()
            .map(|(glyph, text)| {
                Ok(UsedCode {
                    glyph: *glyph,
                    code: self.program.code(*glyph)?,
                    width: self.program.advance(*glyph),
                    text,
                })
            })
            .collect::<FontEmbeddingResult<Vec<_>>>()?;
        codes.sort_unstable_by_key(|used| used.code);
        Ok(codes)
    }
}

/// The fonts of a document.
#[derive(Clone, Default)]
pub struct FontSet {
    /// The fonts by the object each will be written as.
    fonts: BTreeMap<ObjectId, EmbeddedFont>,
    /// The standard fonts in use, which are not embedded.
    standard: HashMap<Standard14Font, ObjectRef<StandardFont>>,
    /// The font of text that is not seen, once there is any.
    glyphless: Option<GlyphlessFont>,
}

impl FontSet {
    /// Loads a font program to embed: an OpenType file with TrueType or CFF outlines. A
    /// variable font is embedded as its default instance. A program that was embedded before is
    /// not embedded again.
    ///
    /// # Errors
    /// Fails when the program cannot be loaded, or its license bits forbid embedding.
    pub fn embed(
        &mut self,
        source: FontSource,
        objects: &mut ObjectStore,
    ) -> FontEmbeddingResult<ObjectRef<EmbeddedFont>> {
        let mut fonts = self.fonts.iter();
        if let Some((known, _)) = fonts.find(|(_, font)| font.program.is_from(&source)) {
            return Ok(ObjectRef::from_id(*known));
        }
        let program = Arc::new(FontProgram::load(source)?);
        let reference = objects.reserve()?;
        self.fonts.insert(
            reference.id(),
            EmbeddedFont {
                program,
                usage: GlyphUsage::default(),
            },
        );
        Ok(reference)
    }

    /// Shapes `text`, applying the font's kerning, ligatures and script rules. All of it
    /// must run in one direction, which its script decides.
    ///
    /// # Errors
    /// Fails when `font` is not in this set or the text is too long.
    pub fn shape(
        &self,
        font: ObjectRef<EmbeddedFont>,
        size: f32,
        text: &str,
    ) -> FontEmbeddingResult<ShapedText> {
        self.shape_run(font, size, text, None)
    }

    /// Shapes `text` in `direction`, or that of its script when there is none.
    ///
    /// # Errors
    /// Fails when `font` is not in this set or the text is too long.
    pub fn shape_run(
        &self,
        font: ObjectRef<EmbeddedFont>,
        size: f32,
        text: &str,
        direction: Option<Direction>,
    ) -> FontEmbeddingResult<ShapedText> {
        Ok(ShapedText {
            font,
            size,
            text: text.to_owned(),
            glyphs: self.get(font)?.program.shape(size, text, direction)?,
        })
    }

    /// The standard font `font`, added to `objects` on first use.
    ///
    /// # Errors
    /// Fails when no object numbers are left.
    pub fn standard(
        &mut self,
        font: Standard14Font,
        objects: &mut ObjectStore,
    ) -> FontEmbeddingResult<ObjectRef<StandardFont>> {
        if let Some(known) = self.standard.get(&font) {
            return Ok(*known);
        }
        let added = objects.add(&StandardFont(font))?;
        self.standard.insert(font, added);
        Ok(added)
    }

    /// The font of text that is not seen, added on first use.
    ///
    /// # Errors
    /// Fails when no object numbers are left.
    pub fn glyphless(
        &mut self,
        objects: &mut ObjectStore,
    ) -> FontEmbeddingResult<&mut GlyphlessFont> {
        let font = match self.glyphless.take() {
            Some(font) => font,
            None => GlyphlessFont::new(objects.reserve()?),
        };
        Ok(self.glyphless.insert(font))
    }

    /// Whether no font is embedded.
    pub fn is_empty(&self) -> bool {
        self.fonts.is_empty() && self.glyphless.is_none()
    }

    /// Marks the glyphs of `text` as used.
    ///
    /// # Errors
    /// Fails when the text's font is not in this set.
    pub fn record_usage(&mut self, text: &ShapedText) -> FontEmbeddingResult<()> {
        let Entry::Occupied(mut font) = self.fonts.entry(text.font.id()) else {
            return Err(FontEmbeddingError::UnknownFont(text.font.id()));
        };
        let EmbeddedFont { program, usage } = font.get_mut();
        usage.record(text, program);
        Ok(())
    }

    /// The font `reference` refers to.
    pub fn get(&self, reference: ObjectRef<EmbeddedFont>) -> FontEmbeddingResult<&EmbeddedFont> {
        self.fonts
            .get(&reference.id())
            .ok_or(FontEmbeddingError::UnknownFont(reference.id()))
    }

    /// The fonts with the object each is written as.
    pub fn iter(&self) -> impl Iterator<Item = (ObjectId, &EmbeddedFont)> {
        self.fonts.iter().map(|(id, font)| (*id, font))
    }

    /// The font that is written as the object `number`.
    fn written_as(&self, number: u32) -> Option<&EmbeddedFont> {
        let ids = ObjectId::new(number, 0)..=ObjectId::new(number, u16::MAX);
        self.fonts.range(ids).next().map(|(_, font)| font)
    }

    /// The font of text that is not seen, if that is written as the object `number`.
    fn glyphless_written_as(&self, number: u32) -> Option<&GlyphlessFont> {
        let font = self.glyphless.as_ref();
        font.filter(|font| font.reference().id().number == number)
    }

    /// Whether the font of `other` that is written as the object `number` is the same here, with at
    /// least the same glyphs in use; `None` when neither has one.
    pub fn provides(&self, other: &Self, number: u32) -> Option<bool> {
        if let Some(needed) = other.glyphless_written_as(number) {
            let font = self.glyphless_written_as(number);
            return Some(font.is_some_and(|font| font.covers(needed)));
        }
        if self.glyphless_written_as(number).is_some() {
            return Some(false);
        }
        match (self.written_as(number), other.written_as(number)) {
            (None, None) => None,
            (Some(font), Some(needed)) => Some(font.covers(needed)),
            _ => Some(false),
        }
    }

    /// Writes every font, subset to the glyphs used.
    ///
    /// # Errors
    /// Fails when a program cannot be subset.
    pub fn finish(&self, objects: &mut ObjectStore) -> FontEmbeddingResult<()> {
        for (id, font) in &self.fonts {
            objects.define(*id, font)?;
        }
        if let Some(font) = &self.glyphless {
            objects.define(font.reference().id(), font)?;
        }
        Ok(())
    }
}

impl ToPdfObject for EmbeddedFont {
    fn to_pdf_object(&self, objects: &mut ObjectStore) -> ObjectWriteResult<ObjectVariant> {
        let codes = self.used_codes()?;
        let glyph_codes = codes
            .iter()
            .map(|used| (read_fonts::types::GlyphId::new(used.glyph.0), used.code))
            .collect();
        let subset = self
            .program
            .subset(&glyph_codes)
            .map_err(FontEmbeddingError::from)?;
        let program = objects.add(&FontFile(&subset))?;
        let descriptor = objects.add(&FontDescriptor {
            name: &subset.name,
            program: &self.program,
            format: subset.format,
            file: program,
        })?;
        let descendant = objects.add(&CidFont {
            name: &subset.name,
            format: subset.format,
            descriptor,
            glyph_map: None,
            codes: &codes,
        })?;
        let to_unicode = ToUnicodeWriter::new(&codes).write()?;
        let to_unicode = objects.add_stream(to_unicode)?;

        let mut dictionary = DictionaryEncoder::new(objects);
        dictionary.name(b"Type", b"Font");
        dictionary.name(b"Subtype", b"Type0");
        dictionary.name(b"BaseFont", subset.name.as_bytes());
        dictionary.name(b"Encoding", b"Identity-H");
        dictionary.entry(b"DescendantFonts", [descendant].as_slice())?;
        dictionary.entry(b"ToUnicode", &to_unicode)?;
        Ok(dictionary.finish())
    }
}

/// The descendant that holds the glyphs of a Type 0 font.
pub(crate) struct CidFont<'a, D> {
    /// The PostScript name with the subset tag.
    pub(crate) name: &'a str,
    /// The format of the embedded program.
    pub(crate) format: SubsetFormat,
    /// The descriptor.
    pub(crate) descriptor: ObjectRef<D>,
    /// The glyphs of the codes in a TrueType program, unless the codes are their indices.
    pub(crate) glyph_map: Option<ObjectRef<StreamObject>>,
    /// The codes to give widths for, in ascending order.
    pub(crate) codes: &'a [UsedCode<'a>],
}

impl<D> ToPdfObject for CidFont<'_, D> {
    fn to_pdf_object(&self, objects: &mut ObjectStore) -> ObjectWriteResult<ObjectVariant> {
        let text = |text: &str| PdfString::from(text, StringKind::Literal);
        let system_info = Dictionary::from_entries([
            (b"Registry", text("Adobe")),
            (b"Ordering", text("Identity")),
            (b"Supplement", ObjectVariant::Integer(0)),
        ]);

        let mut dictionary = DictionaryEncoder::new(objects);
        dictionary.name(b"Type", b"Font");
        match self.format {
            SubsetFormat::TrueType => {
                dictionary.name(b"Subtype", b"CIDFontType2");
                match &self.glyph_map {
                    Some(map) => dictionary.entry(b"CIDToGIDMap", map)?,
                    None => dictionary.name(b"CIDToGIDMap", b"Identity"),
                }
            }
            SubsetFormat::Cff => dictionary.name(b"Subtype", b"CIDFontType0"),
        }
        dictionary.name(b"BaseFont", self.name.as_bytes());
        dictionary.object(b"CIDSystemInfo", ObjectVariant::Dictionary(system_info));
        dictionary.entry(b"FontDescriptor", &self.descriptor)?;
        dictionary.entry(b"W", &CidWidths(self.codes))?;
        Ok(dictionary.finish())
    }
}

/// The widths of a CID font: the first code of each run of consecutive ones, followed by the
/// widths of the run.
struct CidWidths<'a>(&'a [UsedCode<'a>]);

impl ToPdfObject for CidWidths<'_> {
    fn to_pdf_object(&self, objects: &mut ObjectStore) -> ObjectWriteResult<ObjectVariant> {
        let mut entries = Vec::new();
        for run in self
            .0
            .chunk_by(|used, next| used.code.checked_add(1) == Some(next.code))
        {
            let Some(first) = run.first() else {
                continue;
            };
            let widths: Vec<f32> = run.iter().map(|used| used.width).collect();
            entries.push(ObjectVariant::Integer(i64::from(first.code)));
            entries.push(widths.as_slice().to_pdf_object(objects)?);
        }
        Ok(ObjectVariant::Array(entries.into()))
    }
}
