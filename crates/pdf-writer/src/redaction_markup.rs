//! Text in XML and other markup.

use pdf_object_reader::text_string;
use pdf_page_content::TextQuery;

/// The marks that start text in UTF-16, by the order of its bytes.
const LITTLE_ENDIAN_MARK: &[u8] = &[0xff, 0xfe];
/// The longest name or number of a character reference.
const LONGEST_REFERENCE: usize = 10;

/// The text of markup.
pub(crate) struct MarkupText {
    /// The whole markup, with character references replaced.
    markup: String,
    /// The text between the tags.
    joined: String,
    /// The same with a space for each tag.
    spaced: String,
}

impl MarkupText {
    /// Reads markup in UTF-8 or marked UTF-16; `None` when it is in neither.
    pub(crate) fn decode(bytes: &[u8]) -> Option<Self> {
        if let Some(body) = bytes.strip_prefix(LITTLE_ENDIAN_MARK) {
            let (units, _) = body.as_chunks();
            let units = units.iter().copied().map(u16::from_le_bytes);
            let units: Vec<u16> = units.collect();
            return String::from_utf16(&units).ok().map(|text| Self::new(&text));
        }
        match std::str::from_utf8(bytes) {
            Ok(text) => Some(Self::new(text)),
            Err(_) if bytes.starts_with(&[0xfe, 0xff]) => {
                text_string::decode(bytes).ok().map(|text| Self::new(&text))
            }
            Err(_) => None,
        }
    }

    /// Reads `markup`.
    pub(crate) fn new(markup: &str) -> Self {
        let mut text = Self {
            markup: with_characters(markup),
            joined: String::new(),
            spaced: String::new(),
        };
        let mut is_tag = false;
        for character in markup.chars() {
            match character {
                '<' => {
                    is_tag = true;
                    text.spaced.push(' ');
                }
                '>' if is_tag => is_tag = false,
                character if !is_tag => {
                    text.joined.push(character);
                    text.spaced.push(character);
                }
                _ => {}
            }
        }
        text.joined = with_characters(&text.joined);
        text.spaced = with_characters(&text.spaced);
        text
    }

    /// Whether `query` occurs in it, also where tags divide it.
    pub(crate) fn has(&self, query: &TextQuery) -> bool {
        let texts = [&self.markup, &self.joined, &self.spaced];
        texts.into_iter().any(|text| query.occurs_in(text))
    }
}

/// `text` with the characters that its character references stand for.
fn with_characters(text: &str) -> String {
    let mut replaced = String::with_capacity(text.len());
    let mut rest = text;
    while let Some((before, after)) = rest.split_once('&') {
        replaced.push_str(before);
        let reference = after.split_once(';');
        let known = reference.and_then(|(name, after)| {
            let character = (name.len() <= LONGEST_REFERENCE).then(|| referenced(name))??;
            Some((character, after))
        });
        rest = match known {
            Some((character, after)) => {
                replaced.push(character);
                after
            }
            None => {
                replaced.push('&');
                after
            }
        };
    }
    replaced.push_str(rest);
    replaced
}

/// The character that the reference `name` stands for.
fn referenced(name: &str) -> Option<char> {
    match name {
        "amp" => return Some('&'),
        "lt" => return Some('<'),
        "gt" => return Some('>'),
        "quot" => return Some('"'),
        "apos" => return Some('\''),
        "nbsp" => return Some('\u{A0}'),
        _ => {}
    }
    let number = name.strip_prefix('#')?;
    let code = match number.strip_prefix(['x', 'X']) {
        Some(digits) => u32::from_str_radix(digits, 16).ok()?,
        None => number.parse().ok()?,
    };
    char::from_u32(code)
}
