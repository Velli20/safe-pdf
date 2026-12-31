//! Searches for the glyphs that show a text.

use std::collections::BTreeSet;

use crate::{
    ligature::Ligature,
    page_content::PageContent,
    text_line::GlyphPosition,
    text_query::{SearchedCharacter, TextQuery},
};

/// The fewest characters of a query that is also searched for without the gaps between glyphs.
/// Shorter ones would match parts of neighboring words.
const FEWEST_JOINED: usize = 5;

/// A character without the gap before it.
struct JoinedCharacter {
    /// The character.
    character: char,
    /// The glyph that shows it.
    glyph: GlyphPosition,
}

impl SearchedCharacter for JoinedCharacter {
    fn character(&self) -> char {
        self.character
    }
}

impl PageContent {
    /// The glyphs that show `query`, within lines and where it continues on the next one.
    ///
    /// Text that is clipped or drawn invisibly is found too. Of a ligature that is only partly in
    /// a match, the whole glyph is. Queries of at least five characters are also found where the
    /// gaps between glyphs look like spaces, as in letterspaced text, or where the glyphs are
    /// drawn one after another in different places.
    #[must_use]
    pub fn glyphs_showing(&self, query: &TextQuery) -> BTreeSet<GlyphPosition> {
        let mut found = BTreeSet::new();
        self.add_from_lines(query, &mut found);
        self.add_from_paragraphs(query, &mut found);
        self.add_joined(query, &mut found);
        found
    }

    /// Adds the glyphs of matches within lines.
    fn add_from_lines(&self, query: &TextQuery, found: &mut BTreeSet<GlyphPosition>) {
        for span in self.find(query) {
            let line = self.lines.get(span.line);
            let characters = line.and_then(|line| line.characters.get(span.characters));
            let characters = characters.unwrap_or_default().iter();
            found.extend(characters.filter_map(|character| character.glyph));
        }
    }

    /// Adds the glyphs of matches within paragraphs.
    fn add_from_paragraphs(&self, query: &TextQuery, found: &mut BTreeSet<GlyphPosition>) {
        let matches = self.find_in_paragraphs(query);
        if matches.is_empty() {
            return;
        }
        let columns = self.text_columns();
        for matched in matches {
            let id = matched.span.paragraph;
            let column = columns.get(id.column);
            let paragraph = column.and_then(|column| column.paragraphs.get(id.index));
            let text = paragraph.and_then(|paragraph| self.paragraph_text(paragraph));
            let Some(text) = text else {
                continue;
            };
            let characters = text.characters.get(matched.span.characters);
            let characters = characters.unwrap_or_default().iter();
            let glyphs = characters.filter_map(|character| character.glyph);
            found.extend(glyphs.map(|glyph| glyph.position));
        }
    }

    /// Adds the glyphs of matches in the text as it is drawn, without the spaces that gaps stand
    /// for.
    fn add_joined(&self, query: &TextQuery, found: &mut BTreeSet<GlyphPosition>) {
        let query = query.without_ligatures();
        if query.text.chars().count() < FEWEST_JOINED {
            return;
        }
        let characters = self.joined_characters();
        for range in query.needle().occurrences(&characters) {
            let characters = characters.get(range).unwrap_or_default();
            found.extend(characters.iter().map(|character| character.glyph));
        }
    }

    /// The characters of all glyphs in drawing order.
    fn joined_characters(&self) -> Vec<JoinedCharacter> {
        let texts = self
            .objects
            .iter()
            .filter_map(|object| object.text().map(|text| (object.id, text)));
        texts
            .flat_map(|(object, text)| {
                let glyphs = text.glyphs.iter().enumerate();
                glyphs.flat_map(move |(glyph, shown)| {
                    JoinedCharacter::of_glyph(
                        shown.unicode.as_slice(),
                        GlyphPosition { object, glyph },
                    )
                })
            })
            .collect()
    }
}

impl JoinedCharacter {
    /// The characters `unicode` of `glyph`, with the letters of ligatures.
    fn of_glyph(unicode: &[char], glyph: GlyphPosition) -> Vec<Self> {
        let letters = unicode.iter().flat_map(|found| Ligature(*found).letters());
        letters.map(|character| Self { character, glyph }).collect()
    }
}
