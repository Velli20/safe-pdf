//! Characters and references in XML.

use std::borrow::Cow;

use crate::error::{FormDataError, FormDataResult};

/// The longest reference to a character, without what surrounds it.
const MAX_REFERENCE_LENGTH: usize = 12;

/// Text as it is in an XML file.
#[derive(Clone, Copy)]
pub(crate) struct XmlText<'a>(pub(crate) &'a str);

impl<'a> XmlText<'a> {
    /// The text with its references replaced. Only those to characters and the entities that
    /// XML defines itself are known.
    ///
    /// # Errors
    /// Fails when there is another reference.
    pub(crate) fn decode(self) -> FormDataResult<Cow<'a, str>> {
        if !self.0.contains(['&', '\r']) {
            return Ok(Cow::Borrowed(self.0));
        }
        let mut decoded = String::with_capacity(self.0.len());
        let mut rest = self.0;
        while let Some(start) = rest.find(['&', '\r']) {
            let (plain, special) = rest.split_at(start);
            decoded.push_str(plain);
            if let Some(after) = special.strip_prefix('\r') {
                // Every line ending is read as a line feed.
                decoded.push('\n');
                rest = after.strip_prefix('\n').unwrap_or(after);
                continue;
            }
            let reference = special.strip_prefix('&').unwrap_or(special);
            let length = reference
                .bytes()
                .take(MAX_REFERENCE_LENGTH)
                .position(|byte| byte == b';')
                .ok_or(FormDataError::Xml("an unfinished reference"))?;
            let (name, after) = reference.split_at(length);
            decoded.push(Self::referenced(name)?);
            rest = after.strip_prefix(';').unwrap_or(after);
        }
        decoded.push_str(rest);
        Ok(Cow::Owned(decoded))
    }

    /// The character that the reference `name` stands for.
    fn referenced(name: &str) -> FormDataResult<char> {
        let number = match name {
            "amp" => return Ok('&'),
            "lt" => return Ok('<'),
            "gt" => return Ok('>'),
            "quot" => return Ok('"'),
            "apos" => return Ok('\''),
            _ => name
                .strip_prefix('#')
                .ok_or(FormDataError::Xml("a reference to an unknown entity"))?,
        };
        let code = match number.strip_prefix('x') {
            Some(digits) => u32::from_str_radix(digits, 16),
            None => number.parse(),
        };
        code.ok()
            .and_then(char::from_u32)
            .filter(|character| Self::is_allowed(*character))
            .ok_or(FormDataError::Xml("a reference to no character"))
    }

    /// Whether XML can represent `character`.
    fn is_allowed(character: char) -> bool {
        match character {
            '\t' | '\n' | '\r' => true,
            '\u{FFFE}' | '\u{FFFF}' => false,
            _ => character >= ' ',
        }
    }

    /// Appends this text, which is not from an XML file, to `file` in such a way that it is
    /// read as it is. Returns `None` when XML cannot represent it.
    pub(crate) fn encode(self, file: &mut String) -> Option<()> {
        for character in self.0.chars() {
            match character {
                '&' => file.push_str("&amp;"),
                '<' => file.push_str("&lt;"),
                '>' => file.push_str("&gt;"),
                '"' => file.push_str("&quot;"),
                // Line endings and, in attributes, tabs would be read as something else.
                '\t' => file.push_str("&#9;"),
                '\n' => file.push_str("&#10;"),
                '\r' => file.push_str("&#13;"),
                _ if Self::is_allowed(character) => file.push(character),
                _ => return None,
            }
        }
        Some(())
    }
}
