//! Font programs ready to embed.

/// How a program is stored.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SubsetFormat {
    /// An OpenType file with TrueType outlines.
    TrueType,
    /// A bare CFF program.
    Cff,
}

/// A font program holding all or only some of its glyphs.
#[derive(Debug, Clone)]
pub struct FontSubset {
    /// The program bytes.
    pub data: Vec<u8>,
    /// The program format, which decides how it is embedded.
    pub format: SubsetFormat,
    /// The PostScript name, after a six-letter tag when glyphs were left out.
    pub name: String,
}
