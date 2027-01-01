//! The choice between fonts that can show new text.

use std::sync::Arc;

use pdf_font::pdf_font_handle::PdfFontHandle;
use pdf_font_embedding::EmbeddedFont;
use pdf_object_reader::pdf_name::PdfName;
use pdf_object_writer::ObjectRef;

use crate::{
    divided_text::FontRun,
    document_assets::DocumentAssets,
    error::{WriteError, WriteResult},
    fallback_fonts::FallbackFonts,
    replacement_fonts::{LoadedPageFont, LoadedStandardFont, ReplacementFont, ReplacementFonts},
};

/// One of the fonts that text is divided between.
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Candidate<'a> {
    /// The one the existing text has.
    Own,
    /// Another one of the page.
    Page(OtherFont<'a>),
    /// One embedded while editing.
    Embedded(ObjectRef<EmbeddedFont>),
    /// The standard font.
    Standard,
    /// The one of the [`FallbackFonts`] at this index.
    Fallback(usize),
}

/// Another font of the page.
#[derive(Clone, Copy)]
pub(crate) struct OtherFont<'a> {
    /// The name it has in the resources of the page.
    pub(crate) name: &'a PdfName,
    /// The font.
    pub(crate) handle: &'a Arc<PdfFontHandle>,
}

impl PartialEq for OtherFont<'_> {
    fn eq(&self, other: &Self) -> bool {
        self.name == other.name
    }
}

/// Divides text by the fonts that show it.
pub(crate) struct FontChoice<'a, 'f> {
    /// The fonts to choose from.
    fonts: &'a ReplacementFonts<'f>,
    /// The document, which gets the ones that are used.
    assets: &'a mut DocumentAssets,
    /// The standard font, once it was needed.
    standard: Option<LoadedStandardFont>,
    /// The fallback fonts of the font system, once they were needed.
    system: FallbackFonts,
}

impl<'a, 'f> FontChoice<'a, 'f> {
    /// Prepares to choose from `fonts` for text in the document of `assets`.
    pub(crate) fn new(fonts: &'a ReplacementFonts<'f>, assets: &'a mut DocumentAssets) -> Self {
        Self {
            fonts,
            assets,
            standard: None,
            system: FallbackFonts::default(),
        }
    }

    /// Divides `text`: all of it is shown in the first font that has all its characters, or else
    /// each in the first that has it.
    ///
    /// # Errors
    /// Fails when no font has some of the characters.
    pub(crate) fn choose(mut self, text: &str) -> WriteResult<Vec<FontRun<ReplacementFont>>> {
        let whole = self.whole(text)?;
        let runs = match whole {
            Some(font) => vec![FontRun {
                font,
                text: text.to_owned(),
            }],
            None => self.divide(text)?,
        };
        let loaded = runs.into_iter().map(|run| {
            Ok(FontRun {
                font: self.load(run.font)?,
                text: run.text,
            })
        });
        loaded.collect()
    }

    /// The first font that has all characters of `text`.
    fn whole(&mut self, text: &str) -> WriteResult<Option<Candidate<'f>>> {
        for font in &self.fonts.candidates {
            if self.has(*font, text)? {
                return Ok(Some(*font));
            }
        }
        if self.fonts.uses_fallback_fonts {
            self.system = FallbackFonts::load(self.fonts.fonts, text);
        }
        Ok(self.system.covering(text)?.map(Candidate::Fallback))
    }

    /// Divides `text`, which no font has all characters of, between several fonts.
    fn divide(&mut self, text: &str) -> WriteResult<Vec<FontRun<Candidate<'f>>>> {
        FontRun::divide(text, |cluster, previous| {
            // Spaces do not divide words of the same font.
            let previous = previous.filter(|_| cluster.chars().all(char::is_whitespace));
            for font in previous.into_iter().chain(&self.fonts.candidates).copied() {
                if self.has(font, cluster)? {
                    return Ok(Some(font));
                }
            }
            Ok(self.system.covering(cluster)?.map(Candidate::Fallback))
        })
    }

    /// Whether `font` can show all of `text`.
    fn has(&mut self, font: Candidate<'_>, text: &str) -> WriteResult<bool> {
        match font {
            Candidate::Own => self.fonts.can_show(self.fonts.own, text),
            Candidate::Page(font) => self.fonts.can_show(font.handle, text),
            Candidate::Embedded(font) => {
                let shaped = self.fonts.shape(font, text, None, self.assets)?;
                Ok(shaped.is_complete())
            }
            // It has no characters that are written from top to bottom.
            Candidate::Standard if self.fonts.is_vertical() => Ok(false),
            Candidate::Standard => {
                let standard = self.standard()?;
                self.fonts.can_show(&standard.handle, text)
            }
            Candidate::Fallback(index) => self.system.has(index, text),
        }
    }

    /// Prepares `font` to show text, and embeds it when it is a fallback font.
    fn load(&mut self, font: Candidate<'_>) -> WriteResult<ReplacementFont> {
        Ok(match font {
            Candidate::Own => ReplacementFont::Own,
            Candidate::Page(OtherFont { name, handle }) => ReplacementFont::Page(LoadedPageFont {
                name: name.clone(),
                handle: Arc::clone(handle),
            }),
            Candidate::Embedded(font) => ReplacementFont::Embedded(font),
            Candidate::Standard => ReplacementFont::Standard(self.standard()?),
            Candidate::Fallback(index) => {
                let source = self.system.source(index).ok_or(WriteError::UnknownText)?;
                ReplacementFont::Embedded(self.assets.embed_font(source.clone())?)
            }
        })
    }

    /// The standard font, which is loaded once.
    fn standard(&mut self) -> WriteResult<LoadedStandardFont> {
        if let Some(standard) = &self.standard {
            return Ok(standard.clone());
        }
        let standard = self.fonts.load_standard_font()?;
        self.standard = Some(standard.clone());
        Ok(standard)
    }
}
