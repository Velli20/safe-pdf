//! Searches for text in bytes of unknown meaning.

use pdf_page_content::TextQuery;

/// The fewest bytes of a text that is searched for in all data. Shorter ones occur by chance.
const FEWEST_BYTES: usize = 4;
/// The same for data that is no text at all, such as samples and font programs.
const FEWEST_BINARY_BYTES: usize = 6;

/// How the characters of a text are stored.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Encoding {
    /// UTF-8, and with it ASCII.
    Utf8,
    /// UTF-16 with the high byte first.
    BigEndian,
    /// UTF-16 with the low byte first.
    LittleEndian,
    /// One byte for each of the first 256 characters.
    Latin1,
}

/// A text as bytes.
struct EncodedText {
    /// The bytes.
    bytes: Vec<u8>,
    /// How they stand for the text.
    encoding: Encoding,
    /// Whether upper and lower case differ.
    matches_case: bool,
    /// Whether only whole words match.
    whole_words: bool,
}

/// Texts in all encodings they can have in a file.
pub(crate) struct EncodedTexts(Vec<EncodedText>);

impl EncodedTexts {
    /// Encodes `queries`.
    pub(crate) fn new(queries: &[TextQuery]) -> Self {
        let mut texts = Vec::new();
        for query in queries {
            let mut variants = vec![query.text.clone()];
            if !query.matches_case {
                variants.extend([query.text.to_lowercase(), query.text.to_uppercase()]);
            }
            variants.sort();
            variants.dedup();
            for text in variants {
                texts.extend(EncodedText::all(&text, query));
            }
        }
        Self(texts)
    }

    /// Whether one of them occurs in `data`, which is `binary` when it holds no text.
    pub(crate) fn are_in(&self, data: &[u8], is_binary: bool) -> bool {
        let fewest = if is_binary {
            FEWEST_BINARY_BYTES
        } else {
            FEWEST_BYTES
        };
        let mut texts = self.0.iter().filter(|text| text.bytes.len() >= fewest);
        texts.any(|text| text.is_in(data))
    }
}

impl EncodedText {
    /// `text`, which `query` searches for, in every encoding that can hold it.
    fn all(text: &str, query: &TextQuery) -> Vec<Self> {
        let encoded = |bytes, encoding| Self {
            bytes,
            encoding,
            matches_case: query.matches_case,
            whole_words: query.whole_words,
        };
        let units = || text.encode_utf16();
        let mut all = vec![
            encoded(text.as_bytes().to_vec(), Encoding::Utf8),
            encoded(
                units().flat_map(u16::to_be_bytes).collect(),
                Encoding::BigEndian,
            ),
            encoded(
                units().flat_map(u16::to_le_bytes).collect(),
                Encoding::LittleEndian,
            ),
        ];
        let bytes: Option<Vec<u8>> = text.chars().map(|found| u8::try_from(found).ok()).collect();
        if let Some(bytes) = bytes.filter(|_| !text.is_ascii()) {
            all.push(encoded(bytes, Encoding::Latin1));
        }
        all
    }

    /// Whether it occurs in `data`.
    fn is_in(&self, data: &[u8]) -> bool {
        let Some(first) = self.bytes.first() else {
            return false;
        };
        let mut windows = data.windows(self.bytes.len()).enumerate();
        windows.any(|(start, window)| {
            window
                .first()
                .is_some_and(|found| found.eq_ignore_ascii_case(first))
                && self.is_same(window)
                && (!self.whole_words || self.is_separate(data, start))
        })
    }

    /// Whether `window` is the text.
    fn is_same(&self, window: &[u8]) -> bool {
        if self.matches_case {
            window == self.bytes
        } else {
            window.eq_ignore_ascii_case(&self.bytes)
        }
    }

    /// Whether no letter or digit adjoins the text at `start` of `data`. Only those of ASCII are
    /// known.
    fn is_separate(&self, data: &[u8], start: usize) -> bool {
        let width = match self.encoding {
            Encoding::Utf8 | Encoding::Latin1 => 1_usize,
            Encoding::BigEndian | Encoding::LittleEndian => 2,
        };
        let end = start.saturating_add(self.bytes.len());
        let before = start
            .checked_sub(width)
            .and_then(|from| data.get(from..start));
        let after = data.get(end..end.saturating_add(width));
        let is_letter = |unit: &[u8]| {
            let character = match (self.encoding, unit) {
                (Encoding::Utf8 | Encoding::Latin1, [character])
                | (Encoding::BigEndian, [0, character])
                | (Encoding::LittleEndian, [character, 0]) => *character,
                _ => return false,
            };
            character.is_ascii_alphanumeric() || character == b'_'
        };
        !before.is_some_and(is_letter) && !after.is_some_and(is_letter)
    }
}
