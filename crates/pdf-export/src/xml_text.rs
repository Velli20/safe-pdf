//! Text in XML.

use std::fmt::{self, Display, Formatter, Write};

/// Text that is written so that none of it is read as markup, also within quotes. Characters that
/// XML cannot hold are left out.
pub(crate) struct XmlText<'a>(pub(crate) &'a str);

impl Display for XmlText<'_> {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> fmt::Result {
        for character in self.0.chars() {
            match character {
                '&' => formatter.write_str("&amp;")?,
                '<' => formatter.write_str("&lt;")?,
                '>' => formatter.write_str("&gt;")?,
                '"' => formatter.write_str("&quot;")?,
                '\t' | '\n' | '\r' => formatter.write_char(' ')?,
                '\0'..='\u{1F}' | '\u{FFFE}' | '\u{FFFF}' => {}
                _ => formatter.write_char(character)?,
            }
        }
        Ok(())
    }
}
