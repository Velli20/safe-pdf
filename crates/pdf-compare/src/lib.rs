//! What differs between two documents, or two versions of one.
//!
//! This crate only reads: it takes the text that pages show and the pixels they were drawn as, and
//! returns the differences as data. It does not open files or draw.
//!
//! # Text
//!
//! [`TextComparison`] compares the words of two [`DocumentText`]s in the order they are drawn, so
//! where lines and pages end does not matter. These are no differences either:
//!
//! - the width of spaces, a missing or an additional one, and ligatures;
//! - whether a word is divided by a hyphen at the end of a line;
//! - page numbers in the margins, and the number of pages beside them.
//!
//! Lines at the top and bottom of pages that repeat on nearby pages, such as page headers, are
//! kept apart from the other text, which continues over them. Each is compared once, where it first
//! occurs. A header that is missing on some of its pages only is therefore not found, and neither
//! are headers recognized that differ on every page by more than one number.
//!
//! Text that is in another place among the rest is [returned as moved](DocumentDifferences::moved)
//! when it is at least 8 words long, or 3 when nothing else changed next to it. Shorter text is
//! returned as removed and added.
//!
//! The work is divided into steps, between which the caller can stop. Time and memory grow
//! linearly with the number of words, apart from sorting: where texts have little in common, the
//! search for the fewest changes is limited, and more than needed can be returned as changed. A
//! step is short, but some go over all words once.
//!
//! # Appearance
//!
//! [`AppearanceTolerance::compare`] compares the pixels of two pages, and [`PageMatching`] tells
//! which pages belong together.
#![deny(missing_docs)]
#![warn(unreachable_pub)]

mod alignment;
mod anchors;
mod appearance;
mod change;
mod differing_tiles;
mod document_text;
mod edit_path;
mod letters;
mod moved_text;
mod page_image;
mod page_look;
mod page_matching;
mod repeated_lines;
mod text_comparison;
mod text_difference;
mod text_range;
mod vocabulary;
mod word_sequence;

pub use appearance::{AppearanceDifference, AppearanceTolerance};
pub use document_text::DocumentText;
pub use page_image::{ImageSizeError, PageImage};
pub use page_look::PageLook;
pub use page_matching::{PageMatching, PagePair};
pub use text_comparison::TextComparison;
pub use text_difference::{DifferenceKind, DocumentDifferences, MovedText, TextDifference};
pub use text_range::{TextArea, TextRange};
