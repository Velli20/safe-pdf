//! Fonts that new text in existing content is shown in.

use std::sync::Arc;

use pdf_content_stream_operators::PdfTextItem;
use pdf_font::{Standard14Font, pdf_font_handle::PdfFontHandle};
use pdf_font_embedding::{EmbeddedFont, ShapedText, StandardFont};
use pdf_object_writer::ObjectRef;
use pdf_text_engine::{FontSystem, TextError, text::PdfTextRun, text_parameters::TextParameters};

use crate::{
    divided_text::FontRun,
    document_assets::DocumentAssets,
    error::{WriteError, WriteResult},
    fallback_fonts::FallbackFonts,
};

/// The width of a space shown as a gap, in thousandths of the font size, for fonts without a
/// glyph for it.
const SPACE_WIDTH: f32 = 280.0;

/// Chooses fonts for new text that looks like existing text.
#[derive(Clone)]
pub(crate) struct ReplacementFonts<'a> {
    /// Loads fonts and tells what they can draw.
    pub(crate) fonts: &'a FontSystem,
    /// The font of the existing text.
    pub(crate) own: &'a PdfFontHandle,
    /// Fonts of the document to use when that lacks a character, in the order they are tried.
    pub(crate) embedded: Vec<ObjectRef<EmbeddedFont>>,
    /// The size and spacing of the new text.
    pub(crate) parameters: TextParameters,
}

/// A font that part of new text is shown in.
#[derive(Clone)]
pub(crate) enum ReplacementFont {
    /// The one the existing text has.
    Own,
    /// One embedded while editing.
    Embedded(ObjectRef<EmbeddedFont>),
    /// The standard font that looks most like that of the text.
    Standard(LoadedStandardFont),
}

/// A standard font that new text can be shown in.
#[derive(Clone)]
pub(crate) struct LoadedStandardFont {
    /// Which one it is.
    font: Standard14Font,
    /// The font as it is drawn.
    handle: Arc<PdfFontHandle>,
}

/// One of the fonts that text is divided between.
#[derive(Clone, Copy, PartialEq)]
enum Candidate {
    /// The one the existing text has.
    Own,
    /// One embedded while editing.
    Embedded(ObjectRef<EmbeddedFont>),
    /// The standard font.
    Standard,
    /// The one of the [`FallbackFonts`] at this index.
    Fallback(usize),
}

/// New text in one font, ready to be shown.
#[derive(Debug, Clone)]
pub(crate) struct PreparedText {
    /// The text in its font.
    pub(crate) content: PreparedContent,
    /// How far it moves what follows, in text space.
    pub(crate) width: f32,
}

/// New text as the operators for its font take it.
#[derive(Debug, Clone)]
pub(crate) enum PreparedContent {
    /// Strings for the font of the existing text.
    Own(Vec<PdfTextItem>),
    /// Text shaped with an embedded font.
    Embedded(ShapedText),
    /// Strings for a standard font.
    Standard {
        /// The font.
        font: Standard14Font,
        /// The strings.
        items: Vec<PdfTextItem>,
    },
}

impl PreparedContent {
    /// Whether it shows glyphs, instead of only leaving a gap for spaces.
    pub(crate) fn shows_glyphs(&self) -> bool {
        match self {
            Self::Embedded(_) => true,
            Self::Own(items) | Self::Standard { items, .. } => {
                let mut items = items.iter();
                items.any(|item| matches!(item, PdfTextItem::Text(_)))
            }
        }
    }
}

impl ReplacementFonts<'_> {
    /// Divides `text` by the fonts that show it: the first font that has all its characters, or
    /// else the first for each. Fallback fonts are embedded when they are used.
    ///
    /// # Errors
    /// Fails when no font has some of the characters.
    pub(crate) fn choose(
        &self,
        text: &str,
        assets: &mut DocumentAssets,
    ) -> WriteResult<Vec<FontRun<ReplacementFont>>> {
        let whole = |font| {
            Ok(vec![FontRun {
                font,
                text: text.to_owned(),
            }])
        };
        if self.can_show(self.own, text)? {
            return whole(ReplacementFont::Own);
        }
        for font in &self.embedded {
            if self.can_shape(*font, text, assets)? {
                return whole(ReplacementFont::Embedded(*font));
            }
        }
        let standard = self.standard_font()?;
        if self.can_show(&standard.handle, text)? {
            return whole(ReplacementFont::Standard(standard));
        }
        let fallback = FallbackFonts::load(self.fonts, text);
        if let Some(source) = fallback
            .covering(text)?
            .and_then(|index| fallback.source(index))
        {
            let font = assets.embed_font(source.clone())?;
            return whole(ReplacementFont::Embedded(font));
        }
        self.divide(text, &standard, &fallback, assets)
    }

    /// Divides `text`, which no font has all characters of, between several fonts.
    fn divide(
        &self,
        text: &str,
        standard: &LoadedStandardFont,
        fallback: &FallbackFonts,
        assets: &mut DocumentAssets,
    ) -> WriteResult<Vec<FontRun<ReplacementFont>>> {
        let mut candidates = vec![Candidate::Own];
        candidates.extend(self.embedded.iter().copied().map(Candidate::Embedded));
        candidates.push(Candidate::Standard);
        let runs = FontRun::divide(text, |cluster, previous| {
            // Spaces do not divide words of the same font.
            let previous = previous.filter(|_| cluster.chars().all(char::is_whitespace));
            for font in previous.into_iter().chain(&candidates).copied() {
                let has_cluster = match font {
                    Candidate::Own => self.can_show(self.own, cluster)?,
                    Candidate::Standard => self.can_show(&standard.handle, cluster)?,
                    Candidate::Embedded(font) => self.can_shape(font, cluster, assets)?,
                    Candidate::Fallback(index) => fallback.has(index, cluster)?,
                };
                if has_cluster {
                    return Ok(Some(font));
                }
            }
            Ok(fallback.covering(cluster)?.map(Candidate::Fallback))
        })?;
        runs.into_iter()
            .map(|run| {
                let font = match run.font {
                    Candidate::Own => ReplacementFont::Own,
                    Candidate::Embedded(font) => ReplacementFont::Embedded(font),
                    Candidate::Standard => ReplacementFont::Standard(standard.clone()),
                    Candidate::Fallback(index) => {
                        let Some(source) = fallback.source(index) else {
                            return Err(WriteError::UndrawableText(run.text));
                        };
                        ReplacementFont::Embedded(assets.embed_font(source.clone())?)
                    }
                };
                Ok(FontRun {
                    font,
                    text: run.text,
                })
            })
            .collect()
    }

    /// Prepares `text`, all or part of what was chosen to be shown in `font`.
    ///
    /// # Errors
    /// Fails when the font lacks a character.
    pub(crate) fn prepare(
        &self,
        font: &ReplacementFont,
        text: &str,
        assets: &DocumentAssets,
    ) -> WriteResult<PreparedText> {
        let undrawable = || WriteError::UndrawableText(text.to_owned());
        match font {
            ReplacementFont::Own => {
                let items = self.items(self.own, text)?.ok_or_else(undrawable)?;
                Ok(PreparedText {
                    width: self.width(self.own, &items)?,
                    content: PreparedContent::Own(items),
                })
            }
            ReplacementFont::Standard(standard) => {
                let items = self.items(&standard.handle, text)?.ok_or_else(undrawable)?;
                Ok(PreparedText {
                    width: self.width(&standard.handle, &items)?,
                    content: PreparedContent::Standard {
                        font: standard.font,
                        items,
                    },
                })
            }
            ReplacementFont::Embedded(font) => {
                let shaped = self.shape(*font, text, assets)?;
                if !shaped.is_complete() {
                    return Err(undrawable());
                }
                // Codes of two bytes get no word spacing.
                let spacing = self.parameters.character_spacing;
                let spacing: f32 = shaped.glyphs.iter().map(|_| spacing).sum();
                Ok(PreparedText {
                    width: (shaped.width() + spacing) * self.parameters.horizontal_scale,
                    content: PreparedContent::Embedded(shaped),
                })
            }
        }
    }

    /// Whether `font`, which is not embedded while editing, has all of `text`.
    fn can_show(&self, font: &PdfFontHandle, text: &str) -> WriteResult<bool> {
        Ok(self.items(font, text)?.is_some())
    }

    /// Whether the embedded font `font` has all of `text`.
    fn can_shape(
        &self,
        font: ObjectRef<EmbeddedFont>,
        text: &str,
        assets: &DocumentAssets,
    ) -> WriteResult<bool> {
        Ok(self.shape(font, text, assets)?.is_complete())
    }

    /// Shapes `text` with the embedded font `font`, with ordinary spaces for all others.
    fn shape(
        &self,
        font: ObjectRef<EmbeddedFont>,
        text: &str,
        assets: &DocumentAssets,
    ) -> WriteResult<ShapedText> {
        let text = text.replace(char::is_whitespace, " ");
        assets.shape(font, self.parameters.font_size, &text)
    }

    /// Loads the standard font that looks most like that of the existing text.
    fn standard_font(&self) -> WriteResult<LoadedStandardFont> {
        let font = match self.own.spec().substitute_standard14() {
            // They have no letters.
            Standard14Font::Symbol | Standard14Font::ZapfDingbats => Standard14Font::Helvetica,
            font => font,
        };
        let spec = Arc::new(StandardFont(font).spec()?);
        let handle = Arc::new(self.fonts.load_pdf_font(spec)?);
        Ok(LoadedStandardFont { font, handle })
    }

    /// How far `items` move what follows them in `font`.
    fn width(&self, font: &PdfFontHandle, items: &[PdfTextItem]) -> WriteResult<f32> {
        let run = PdfTextRun {
            font,
            items,
            parameters: self.parameters,
        };
        let advance = self.fonts.visit_pdf(&run, |_, _| Ok::<(), TextError>(()))?;
        Ok(advance.x)
    }

    /// The strings that show `text` in `font`, or `None` when it lacks a character. All spaces are
    /// shown as ordinary ones, or as gaps if it has no glyph for them, as in many documents.
    fn items(&self, font: &PdfFontHandle, text: &str) -> WriteResult<Option<Vec<PdfTextItem>>> {
        let text = text.replace(char::is_whitespace, " ");
        let string = |codes: Vec<u8>| PdfTextItem::Text(codes.into());
        if let Some(codes) = self.fonts.encode_drawable(font, &text)? {
            return Ok(Some(vec![string(codes)]));
        }
        let mut items = Vec::new();
        for (index, word) in text.split(' ').enumerate() {
            if index > 0 {
                items.push(PdfTextItem::Adjustment(-SPACE_WIDTH));
            }
            let Some(codes) = self.fonts.encode_drawable(font, word)? else {
                return Ok(None);
            };
            if !codes.is_empty() {
                items.push(string(codes));
            }
        }
        Ok(Some(items))
    }
}
