//! `/ToUnicode` maps, which make drawn text searchable and accessible.

use std::io::Write;

use pdf_cmap::UnicodeSequence;

use crate::{embedded_font::UsedCode, error::FontEmbeddingResult};

/// The most entries a section of a CMap may have.
const SECTION_LEN: usize = 100;

/// What precedes the mappings: the identification of the CMap and its two-byte code space.
const HEADER: &[u8] = b"/CIDInit /ProcSet findresource begin
12 dict begin
begincmap
/CIDSystemInfo <</Registry (Adobe) /Ordering (UCS) /Supplement 0>> def
/CMapName /Adobe-Identity-UCS def
/CMapType 2 def
1 begincodespacerange
<0000> <FFFF>
endcodespacerange
";

/// What follows the mappings.
const FOOTER: &[u8] = b"endcmap
CMapName currentdict /CMap defineresource pop
end
end
";

/// Writes the CMap from a font's glyph codes to the text they stand for.
pub(crate) struct ToUnicodeWriter<'a> {
    /// The codes with a text.
    codes: Vec<&'a UsedCode<'a>>,
}

impl<'a> ToUnicodeWriter<'a> {
    /// Creates a writer for `codes`, leaving out those without a text of their own.
    pub(crate) fn new(codes: &'a [UsedCode<'a>]) -> Self {
        Self {
            codes: codes
                .iter()
                .filter(|used| *used.text != UnicodeSequence::Empty)
                .collect(),
        }
    }

    /// Writes the CMap program.
    pub(crate) fn write(&self) -> FontEmbeddingResult<Vec<u8>> {
        let mut output = HEADER.to_vec();
        for section in self.codes.chunks(SECTION_LEN) {
            writeln!(output, "{} beginbfchar", section.len())?;
            for used in section {
                write!(output, "<{:04X}> <", used.code)?;
                for character in used.text.as_slice() {
                    for unit in character.encode_utf16(&mut [0; 2]) {
                        write!(output, "{unit:04X}")?;
                    }
                }
                writeln!(output, ">")?;
            }
            writeln!(output, "endbfchar")?;
        }
        output.extend_from_slice(FOOTER);
        Ok(output)
    }
}
