//! Fonts that new text in existing content is shown in.

use std::sync::Arc;

use pdf_cmap::WritingMode;
use pdf_content_stream_operators::PdfTextItem;
use pdf_font::{FontWeight, Standard14Font, pdf_font_handle::PdfFontHandle};
use pdf_font_embedding::{Direction, EmbeddedFont, ShapedText, StandardFont};
use pdf_object_reader::pdf_name::PdfName;
use pdf_object_writer::ObjectRef;
use pdf_text_engine::{FontSystem, TextError, text::PdfTextRun, text_parameters::TextParameters};
use unicode_bidi_mirroring::get_mirrored;

use crate::{
    divided_text::{FontRun, TextClusters},
    document_assets::DocumentAssets,
    error::{WriteError, WriteResult},
    font_choice::{Candidate, FontChoice, OtherFont},
    joined_script::ContextualForm,
    page_fonts::PageFont,
    paragraph_style::TextFace,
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
    /// The fonts to use, in the order they are tried.
    pub(crate) candidates: Vec<Candidate<'a>>,
    /// Whether fallback fonts of the font system are tried after them.
    pub(crate) uses_fallback_fonts: bool,
    /// The weight of the standard font, if it is not that of the existing text.
    weight: Option<FontWeight>,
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
    /// Another one of the page.
    Page(LoadedPageFont),
}

/// Another font of the page that new text can be shown in.
#[derive(Clone)]
pub(crate) struct LoadedPageFont {
    /// The name it has in the resources of the page.
    pub(crate) name: PdfName,
    /// The font.
    pub(crate) handle: Arc<PdfFontHandle>,
}

/// A standard font that new text can be shown in.
#[derive(Clone)]
pub(crate) struct LoadedStandardFont {
    /// Which one it is.
    font: Standard14Font,
    /// The font as it is drawn.
    pub(crate) handle: Arc<PdfFontHandle>,
}

/// New text in one font, ready to be shown.
#[derive(Debug, Clone)]
pub(crate) struct PreparedText {
    /// The text in its font.
    pub(crate) content: PreparedContent,
    /// How far it moves what follows in the direction the text runs in, in text space.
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
    /// Strings for another font of the page.
    Page {
        /// The name of the font.
        name: PdfName,
        /// The strings.
        items: Vec<PdfTextItem>,
    },
}

impl PreparedContent {
    /// Whether it shows glyphs, instead of only leaving a gap for spaces.
    pub(crate) fn shows_glyphs(&self) -> bool {
        match self {
            Self::Embedded(_) => true,
            Self::Own(items) | Self::Standard { items, .. } | Self::Page { items, .. } => {
                let mut items = items.iter();
                items.any(|item| matches!(item, PdfTextItem::Text(_)))
            }
        }
    }
}

impl<'a> ReplacementFonts<'a> {
    /// The fonts for text that looks like existing text in the font `own` with these `parameters`:
    /// that font, those of `embedded`, a standard font and the fallback fonts of `fonts`.
    pub(crate) fn new(
        fonts: &'a FontSystem,
        own: &'a PdfFontHandle,
        embedded: impl IntoIterator<Item = ObjectRef<EmbeddedFont>>,
        parameters: TextParameters,
    ) -> Self {
        let mut candidates = vec![Candidate::Own];
        candidates.extend(embedded.into_iter().map(Candidate::Embedded));
        candidates.push(Candidate::Standard);
        Self {
            fonts,
            own,
            candidates,
            uses_fallback_fonts: true,
            weight: None,
            parameters,
        }
    }

    /// The fonts for the same text in `face`. `page_fonts` are those of the page, and `fallback`
    /// draws what those of that weight cannot.
    pub(crate) fn in_face(
        mut self,
        face: TextFace,
        page_fonts: &[PageFont<'a>],
        fallback: Option<ObjectRef<EmbeddedFont>>,
    ) -> Self {
        let weight = match face {
            TextFace::Embedded(font) => {
                self.candidates.insert(0, Candidate::Embedded(font));
                return self;
            }
            TextFace::Weight(weight) => weight,
        };
        let own = self.own.spec().style();
        if own.weight == weight {
            return self;
        }
        let same = page_fonts.iter().filter(|font| {
            font.style.weight == weight
                && font.style.family == own.family
                && font.style.is_italic == own.is_italic
        });
        let same = same.map(|font| {
            Candidate::Page(OtherFont {
                name: font.name,
                handle: font.handle,
            })
        });
        self.candidates = same.collect();
        self.candidates.push(Candidate::Standard);
        self.candidates.extend(fallback.map(Candidate::Embedded));
        // Those of the font system have one weight.
        self.uses_fallback_fonts = false;
        self.weight = Some(weight);
        self
    }

    /// Whether the text runs from top to bottom.
    pub(crate) fn is_vertical(&self) -> bool {
        self.own.spec().writing_mode() == WritingMode::Vertical
    }

    /// The direction of text that is read from right to left if `is_right_to_left`, unless it runs
    /// from top to bottom.
    pub(crate) fn direction(&self, is_right_to_left: bool) -> Direction {
        if self.is_vertical() {
            Direction::TopToBottom
        } else if is_right_to_left {
            Direction::RightToLeft
        } else {
            Direction::LeftToRight
        }
    }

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
        FontChoice::new(self, assets).choose(text)
    }

    /// Prepares `text`, all or part of what was chosen to be shown in `font`, all of which runs in
    /// `direction`.
    ///
    /// # Errors
    /// Fails when the font lacks a character.
    pub(crate) fn prepare(
        &self,
        font: &ReplacementFont,
        text: &str,
        direction: Direction,
        assets: &DocumentAssets,
    ) -> WriteResult<PreparedText> {
        let undrawable = || WriteError::UndrawableText(text.to_owned());
        let items = |handle| {
            let items = match direction {
                Direction::RightToLeft => self.items(handle, &text.displayed_from_left()),
                _ => self.items(handle, text),
            };
            items?.ok_or_else(undrawable)
        };
        match font {
            ReplacementFont::Own => {
                let items = items(self.own)?;
                Ok(PreparedText {
                    width: self.width(self.own, &items)?,
                    content: PreparedContent::Own(items),
                })
            }
            ReplacementFont::Page(LoadedPageFont { name, handle }) => {
                let items = items(handle)?;
                Ok(PreparedText {
                    width: self.width(handle, &items)?,
                    content: PreparedContent::Page {
                        name: name.clone(),
                        items,
                    },
                })
            }
            ReplacementFont::Standard(LoadedStandardFont { font, handle }) => {
                let items = items(handle)?;
                Ok(PreparedText {
                    width: self.width(handle, &items)?,
                    content: PreparedContent::Standard { font: *font, items },
                })
            }
            ReplacementFont::Embedded(font) => {
                let shaped = self.shape(*font, text, Some(direction), assets)?;
                let is_vertical = direction == Direction::TopToBottom;
                // The font is only shown from left to right, so glyphs are placed one by one.
                if !shaped.is_complete() || (is_vertical && shaped.glyphs.len() > 1) {
                    return Err(undrawable());
                }
                // Codes of two bytes get no word spacing.
                let spacing = self.parameters.character_spacing;
                let spacing: f32 = shaped.glyphs.iter().map(|_| spacing).sum();
                let scale = if is_vertical {
                    1.0
                } else {
                    self.parameters.horizontal_scale
                };
                Ok(PreparedText {
                    width: (shaped.width() + spacing) * scale,
                    content: PreparedContent::Embedded(shaped),
                })
            }
        }
    }

    /// Whether `font`, which is not embedded while editing, has all of `text`.
    pub(crate) fn can_show(&self, font: &PdfFontHandle, text: &str) -> WriteResult<bool> {
        if !text.chars().all(char::has_one_form) {
            return Ok(false);
        }
        Ok(self.items(font, text)?.is_some())
    }

    /// Shapes `text` with the embedded font `font`, with ordinary spaces for all others.
    /// The script decides in which direction when there is no `direction`.
    pub(crate) fn shape(
        &self,
        font: ObjectRef<EmbeddedFont>,
        text: &str,
        direction: Option<Direction>,
        assets: &DocumentAssets,
    ) -> WriteResult<ShapedText> {
        let text = text.replace(char::is_whitespace, " ");
        let size = self.parameters.font_size;
        match direction {
            Some(direction) => assets.shape_directed(font, size, &text, direction),
            None => assets.shape(font, size, &text),
        }
    }

    /// Loads the standard font that looks most like that of the existing text.
    pub(crate) fn load_standard_font(&self) -> WriteResult<LoadedStandardFont> {
        let mut font = match self.own.spec().substitute_standard14() {
            // They have no letters.
            Standard14Font::Symbol | Standard14Font::ZapfDingbats => Standard14Font::Helvetica,
            font => font,
        };
        if let Some(weight) = self.weight {
            font = font.in_style(weight, self.own.spec().style().is_italic);
        }
        let spec = Arc::new(StandardFont(font).spec()?);
        let handle = Arc::new(self.fonts.load_pdf_font(spec)?);
        Ok(LoadedStandardFont { font, handle })
    }

    /// How far `items` move what follows them in `font`, in the direction it is written in.
    fn width(&self, font: &PdfFontHandle, items: &[PdfTextItem]) -> WriteResult<f32> {
        let run = PdfTextRun {
            font,
            items,
            parameters: self.parameters,
        };
        let advance = self.fonts.visit_pdf(&run, |_, _| Ok::<(), TextError>(()))?;
        Ok(match font.spec().writing_mode() {
            WritingMode::Horizontal => advance.x,
            WritingMode::Vertical => -advance.y,
        })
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

/// Text as fonts show it that text is not shaped with.
trait DisplayedText {
    /// The characters of text from right to left in the order they are drawn in, from the left.
    fn displayed_from_left(&self) -> String;
}

impl DisplayedText for str {
    fn displayed_from_left(&self) -> String {
        let mut clusters: Vec<_> = self.clusters().collect();
        clusters.reverse();
        let characters = clusters.into_iter().flat_map(str::chars);
        characters
            .map(|character| get_mirrored(character).unwrap_or(character))
            .collect()
    }
}
