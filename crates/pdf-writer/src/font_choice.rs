//! The choice between fonts that can show new text.

use std::sync::Arc;

use pdf_font::pdf_font_handle::PdfFontHandle;
use pdf_font_embedding::EmbeddedFont;
use pdf_object_reader::pdf_name::PdfName;
use pdf_object_writer::ObjectRef;
use pdf_text_engine::FallbackFont;

use crate::{
    divided_text::FontRun,
    document_assets::DocumentAssets,
    error::{WriteError, WriteResult},
    fallback_fonts::FallbackFonts,
    new_text_font::{NewTextFont, NewTextFontOrigin},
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
    /// The fonts looked at so far, in the order they are tried.
    candidates: Vec<Candidate<'f>>,
}

impl<'a, 'f> FontChoice<'a, 'f> {
    /// Prepares to choose from `fonts` for text in the document of `assets`.
    pub(crate) fn new(fonts: &'a ReplacementFonts<'f>, assets: &'a mut DocumentAssets) -> Self {
        Self {
            fonts,
            assets,
            standard: None,
            system: FallbackFonts::default(),
            candidates: Vec::new(),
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
            self.log(&run)?;
            Ok(FontRun {
                font: self.load(run.font)?,
                text: run.text,
            })
        });
        loaded.collect()
    }

    /// The first font that has all characters of `text`. Fallback fonts that are closer than the
    /// standard font come before it, and the others last.
    fn whole(&mut self, text: &str) -> WriteResult<Option<Candidate<'f>>> {
        let fonts = self.fonts;
        for font in &fonts.candidates {
            // These are only looked for now because that takes a while.
            if *font == Candidate::Standard {
                let closer = fonts.fonts.closer_fonts_for(&fonts.wanted, text);
                if let Some(font) = self.try_fallback(closer, text)? {
                    return Ok(Some(font));
                }
            }
            self.candidates.push(*font);
            if self.has(*font, text)? {
                return Ok(Some(*font));
            }
        }
        let others = fonts.fonts.fallback_fonts_for(&fonts.wanted, text);
        self.try_fallback(others, text)
    }

    /// Adds the fallback fonts `added` to the candidates, and returns the first of them that has
    /// all characters of `text`.
    fn try_fallback(
        &mut self,
        added: Vec<FallbackFont>,
        text: &str,
    ) -> WriteResult<Option<Candidate<'f>>> {
        let added = self.system.add(added);
        self.candidates
            .extend(added.clone().map(Candidate::Fallback));
        for index in added {
            if self.system.has(index, text)? {
                return Ok(Some(Candidate::Fallback(index)));
            }
        }
        Ok(None)
    }

    /// Divides `text`, which no font has all characters of, between several fonts.
    fn divide(&mut self, text: &str) -> WriteResult<Vec<FontRun<Candidate<'f>>>> {
        let candidates = std::mem::take(&mut self.candidates);
        FontRun::divide(text, |cluster, previous| {
            // Spaces do not divide words of the same font.
            let previous = previous.filter(|_| cluster.chars().all(char::is_whitespace));
            for font in previous.into_iter().chain(&candidates).copied() {
                if self.has(font, cluster)? {
                    return Ok(Some(font));
                }
            }
            Ok(None)
        })
    }

    /// Notes the font of `run` if the document is only changed to find out which ones are used.
    fn log(&mut self, run: &FontRun<Candidate<'_>>) -> WriteResult<()> {
        let is_shown = !run.text.trim().is_empty();
        if self.assets.font_log.is_none() || !is_shown {
            return Ok(());
        }
        let (text, wanted) = (&run.text, self.fonts.wanted.traits());
        let existing = |handle, origin| NewTextFont::existing(text, wanted, handle, origin);
        let font = match run.font {
            Candidate::Own => existing(self.fonts.own, NewTextFontOrigin::Text),
            Candidate::Page(font) => existing(font.handle, NewTextFontOrigin::Page),
            Candidate::Standard => existing(&self.standard()?.handle, NewTextFontOrigin::Standard),
            Candidate::Embedded(font) => {
                NewTextFont::embedded(text, wanted, self.assets.fonts.get(font)?)
            }
            Candidate::Fallback(index) => {
                let font = self.system.get(index).ok_or(WriteError::UnknownText)?;
                NewTextFont::fallback(text, wanted, font)
            }
        };
        self.assets.font_log.get_or_insert_default().push(font);
        Ok(())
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
                let font = self.system.get(index).ok_or(WriteError::UnknownText)?;
                ReplacementFont::Embedded(self.assets.embed_font(font.source.clone())?)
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
