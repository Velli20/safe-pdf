//! PDF CMap parsing and predefined CMap lookup.

mod cmap_body;
mod cmap_parser;
mod cmap_support;
mod cmap_token;
pub mod code_range;
pub mod error;
pub mod mapping;
pub mod predefined;
mod predefined_table;
#[cfg(feature = "generator")]
mod predefined_table_writer;
pub mod to_unicode;
mod to_unicode_destination;
mod to_unicode_sections;
pub mod type0;
mod type0_embedded;
mod type0_parser;
pub mod unicode_sequence;
pub mod writing_mode;

pub use code_range::{CodeRange, CodeRanges};
pub use mapping::{Cid, CidMapping, PdfCMap, PdfCode};
#[cfg(feature = "generator")]
pub use predefined_table_writer::{PredefinedCMapResource, PredefinedTableCMaps};
pub use to_unicode::{ToUnicodeCMap, ToUnicodeMap};
pub use type0::Type0EncodingCMap;
pub use unicode_sequence::UnicodeSequence;
pub use writing_mode::{WritingMode, WritingModeNameError};
