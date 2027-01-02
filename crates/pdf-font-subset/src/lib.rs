//! Reduction of font programs to the glyphs a document uses.
//!
//! [`SubsetSource`] describes a parsed OpenType program. Its glyphs keep the codes they are
//! shown with, so a program can be reduced after the text that uses it was written:
//!
//! - TrueType programs keep their glyph indices and lose the outlines not used.
//! - CFF programs are rebuilt around the glyphs used, keyed by CID with the codes as CIDs.
//!
//! [`BlankFont`] makes programs for text that is not seen.
//!
//! Whether a license allows subsetting is for the caller to check.
#![deny(missing_docs)]

mod blank_font;
mod cff_dict;
mod cff_subsetter;
mod cff_writer;
mod charstring_calls;
mod error;
mod font_subset;
mod glyf_subsetter;
mod subset_source;

pub use blank_font::BlankFont;
pub use error::FontSubsetError;
pub use font_subset::{FontSubset, SubsetFormat};
pub use subset_source::{FontOutlines, SubsetSource};
