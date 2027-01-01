//! The text of paragraphs on a page.

use std::collections::{HashMap, HashSet};

use num_traits::ToPrimitive;
use pdf_font::FontWeight;
use pdf_graphics::TextAlignment;
use pdf_page_content::{
    PageContent, PageObjectId, ParagraphCharacter, ParagraphText, TextParagraph,
};

use crate::{
    document_block::Paragraph,
    page_item::{ItemMarker, TextItem},
    rich_text::{RichText, TextRun},
};

/// How near the same character is drawn again when that is to look bold, in fractions of the font
/// size.
const REPEAT_SHIFT: f32 = 0.1;

/// Reads the paragraphs of a page with their styles.
pub(crate) struct RichTextReader<'a> {
    /// The page.
    content: &'a PageContent,
    /// The styles of the text objects seen so far, as runs without text.
    styles: HashMap<PageObjectId, TextRun>,
}

impl<'a> RichTextReader<'a> {
    /// Starts to read `content`.
    pub(crate) fn new(content: &'a PageContent) -> Self {
        Self {
            content,
            styles: HashMap::new(),
        }
    }

    /// Reads `paragraph`; `None` when it has no text.
    pub(crate) fn read(&mut self, paragraph: &TextParagraph) -> Option<TextItem> {
        let text = self.content.paragraph_text(paragraph)?;
        let sizes = text.rows.iter().map(|row| row.size);
        let item = TextItem {
            marker: paragraph.marker.as_ref().and_then(|marker| {
                let line = self.content.lines.get(marker.span.line)?;
                Some(ItemMarker {
                    kind: marker.kind,
                    text: line.text_in(marker.span.characters.clone())?,
                })
            }),
            size: sizes.reduce(f32::max)?,
            rows: text.rows.len(),
            paragraph: Paragraph {
                text: self.rich_text(&text),
                alignment: paragraph.alignment.unwrap_or(TextAlignment::Start),
                is_right_to_left: text.is_right_to_left,
            },
        };
        (!item.paragraph.text.is_empty() || item.marker.is_some()).then_some(item)
    }

    /// The characters of `paragraph` after its list marker, with their styles. Words divided at the
    /// end of a row are whole.
    fn rich_text(&mut self, paragraph: &ParagraphText) -> RichText {
        let mut text = RichText::default();
        let mut style = TextRun::default();
        let is_drawn_twice = paragraph.is_drawn_twice();
        let mut start = paragraph.text_start;
        for row in &paragraph.rows {
            let mut drawn = is_drawn_twice.then(|| DrawnCharacters::new(row.size));
            // The space that joins it to the row before comes first.
            let end = if row.is_hyphenated {
                row.characters.end.saturating_sub(1)
            } else {
                row.characters.end
            };
            let characters = paragraph.characters.get(start..end);
            for found in characters.unwrap_or_default() {
                if drawn.as_mut().is_some_and(|drawn| drawn.has(found)) {
                    continue;
                }
                if let Some(glyph) = found.glyph {
                    style = self.style_of(glyph.position.object);
                }
                text.push_character(found.character, &style);
            }
            start = row.characters.end.max(start);
        }
        text.trim_end();
        text
    }

    /// The style of the text object `id`.
    fn style_of(&mut self, id: PageObjectId) -> TextRun {
        let content = self.content;
        let style = self.styles.entry(id).or_insert_with(|| {
            let text = content.object(id).and_then(|object| object.text());
            let Some(font) = text.and_then(|text| text.font.as_ref()) else {
                return TextRun::default();
            };
            let style = font.handle.spec().style();
            TextRun {
                text: String::new(),
                is_bold: style.weight == FontWeight::Bold,
                is_italic: style.is_italic,
            }
        });
        style.clone()
    }
}

/// The characters of a row that are drawn already, to find those drawn again.
struct DrawnCharacters {
    /// The distance that divides the row into steps.
    step: f32,
    /// The characters by the step they start in.
    places: HashSet<(char, i64)>,
}

impl DrawnCharacters {
    /// Starts a row of the font size `size`.
    fn new(size: f32) -> Self {
        Self {
            step: REPEAT_SHIFT * size,
            places: HashSet::new(),
        }
    }

    /// Whether `found` is drawn already. Adds it if not.
    fn has(&mut self, found: &ParagraphCharacter) -> bool {
        let Some(glyph) = found.glyph else {
            return false;
        };
        let Some(place) = (glyph.start.x / self.step).round().to_i64() else {
            return false;
        };
        let near = place.saturating_sub(1)..=place.saturating_add(1);
        let is_drawn = near
            .into_iter()
            .any(|place| self.places.contains(&(found.character, place)));
        if !is_drawn {
            self.places.insert((found.character, place));
        }
        is_drawn
    }
}
