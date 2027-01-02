//! The text of a page, for searching it.

use std::ops::Range;

use pdf_content_stream::ContentStream;
use pdf_document::page::PdfPage;
use pdf_graphics::{geometry::Bounds, quad::Quad};
use pdf_resources::resources::Resources;
use pdf_text_engine::{FontSystem, MissingCharacters};

use crate::{
    content_place::ContentPlace,
    content_reader::{ContentPart, ContentReader},
    font_substitution::SubstitutedFonts,
    line_builder::LineBuilder,
    page_object::{PageObject, PageObjectId, PageObjectKind},
    text_line::{LineCharacter, TextLine},
    text_match::TextMatch,
    text_query::{Needle, TextQuery},
};

/// The text of a page, including that in its form XObjects.
///
/// Text in hidden layers belongs to it. Text in annotations and form fields does not.
#[derive(Clone, Default)]
pub struct PageText {
    /// The text of the page itself, followed by that of the forms on it.
    pub(crate) parts: Vec<TextPart>,
}

impl PageText {
    /// Reads the text that `content`, the parsed content of `page`, shows. A page without content
    /// or a usable page box has none.
    ///
    /// Like drawing, this is best-effort: text with unusable fonts and damaged forms are left
    /// out, as are forms nested deeper or more often than real documents do.
    #[must_use]
    pub fn read(page: &PdfPage, content: Option<&ContentStream>, fonts: &FontSystem) -> Self {
        let mut text = Self::default();
        ContentReader::new(fonts, None, |part| text.add(part)).read_page(page, content);
        text
    }

    /// Reads the text that `content`, that of the appearance of an annotation, shows with
    /// `resources`. Fonts they lack are taken from `fallback_fonts`. Positions are in the
    /// coordinates of the appearance.
    #[must_use]
    pub fn read_appearance(
        content: &ContentStream,
        resources: &Resources,
        fallback_fonts: Option<&Resources>,
        fonts: &FontSystem,
    ) -> Self {
        let mut text = Self::default();
        ContentReader::new(fonts, fallback_fonts, |part| text.add(part)).read(
            &content.operators,
            resources,
            &ContentPlace::default(),
        );
        text
    }

    /// Adds the text of `part`.
    fn add(&mut self, part: ContentPart<'_>) {
        let part = TextPart::new(part.objects);
        if !part.lines.is_empty() {
            self.parts.push(part);
        }
    }

    /// The characters that no available font can draw. Those of invisible text, such as the
    /// recognized text of a scan, are not among them, nor are those that the document does not
    /// name.
    #[must_use]
    pub fn missing_characters(&self) -> MissingCharacters {
        let mut missing = MissingCharacters::default();
        for object in self.parts.iter().flat_map(|part| &part.objects) {
            if let PageObjectKind::Text(text) = &object.kind {
                missing.extend(text.missing_characters());
            }
        }
        missing
    }

    /// The fonts that are drawn instead of those the document asks for, when it does not embed them
    /// or they lack characters. `fonts` is what the text was read with. Invisible text does not
    /// count.
    #[must_use]
    pub fn substituted_fonts(&self, fonts: &FontSystem) -> SubstitutedFonts {
        let mut substituted = SubstitutedFonts::default();
        for object in self.parts.iter().flat_map(|part| &part.objects) {
            if let PageObjectKind::Text(text) = &object.kind {
                substituted.add_text(text, fonts);
            }
        }
        substituted
    }

    /// Where `query` occurs, without overlaps, in drawing order; what is in forms comes after the
    /// rest. It is only found within lines, and not where it is outside the visible box of the
    /// page or of its form, or outside the bounds of the clip it is drawn in.
    ///
    /// Text is compared in the order it is drawn, which for text from right to left can be the
    /// reverse of how it is read. Vertical text is only found within one text object.
    ///
    /// Ligatures such as `\u{FB01}` are the same as the letters they stand for.
    #[must_use]
    pub fn find(&self, query: &TextQuery) -> Vec<TextMatch> {
        let needle = query.without_ligatures().needle();
        let parts = self.parts.iter();
        parts.flat_map(|part| part.find(&needle)).collect()
    }
}

/// The text of one content stream.
#[derive(Clone)]
pub(crate) struct TextPart {
    /// What the content stream paints.
    pub(crate) objects: Vec<PageObject>,
    /// The lines its text forms.
    pub(crate) lines: Vec<TextLine>,
}

impl TextPart {
    /// Finds the lines that the text among `objects` forms.
    pub(crate) fn new(objects: Vec<PageObject>) -> Self {
        let lines = LineBuilder::build(&objects).into_iter();
        Self {
            lines: lines.map(TextLine::without_ligatures).collect(),
            objects,
        }
    }

    /// The matches that can be seen.
    fn find(&self, needle: &Needle) -> Vec<TextMatch> {
        let mut matches = Vec::new();
        for line in &self.lines {
            let found = needle.occurrences(&line.characters);
            matches.extend(
                found
                    .into_iter()
                    .filter_map(|range| self.found(line, range)),
            );
        }
        matches
    }

    /// Describes the characters `range` of `line`, unless they cannot be seen.
    fn found(&self, line: &TextLine, range: Range<usize>) -> Option<TextMatch> {
        let characters = line.characters.get(range.clone())?;
        let areas = self.areas(characters);
        if !areas.iter().any(|area| area.is_visible) {
            return None;
        }
        let quads = areas.into_iter().map(|area| area.quad).collect();
        TextMatch::new(range, line.characters.len(), quads, |range| {
            line.text_in(range)
        })
    }

    /// The areas of `characters`, one for each text object that shows some of them.
    pub(crate) fn areas(&self, characters: &[LineCharacter]) -> Vec<MatchArea> {
        let glyphs: Vec<_> = characters.iter().filter_map(|found| found.glyph).collect();
        let runs = glyphs.chunk_by(|glyph, next| glyph.object == next.object);
        runs.filter_map(|run| {
            let object = run.first()?.object;
            self.area(object, run.iter().map(|position| position.glyph))
        })
        .collect()
    }

    /// The area of `glyphs` of the text object `id`.
    fn area(&self, id: PageObjectId, glyphs: impl Iterator<Item = usize>) -> Option<MatchArea> {
        let object = self.objects.get(id.0)?;
        let quad = object.glyph_area(glyphs)?;
        // The bounds of the object are those of the part inside the clip.
        let seen = object
            .bounds
            .zip(quad.bounds())
            .and_then(|(visible, bounds)| visible.intersection(&bounds));
        Some(MatchArea {
            quad,
            is_visible: seen.is_some(),
        })
    }
}

/// The area of the part of a match or word that one text object shows.
pub(crate) struct MatchArea {
    /// The area in page space.
    pub(crate) quad: Quad,
    /// Whether some of it can be seen.
    pub(crate) is_visible: bool,
}
