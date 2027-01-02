//! What a page draws, as objects that can be selected and changed.
//!
//! [`PageContent::read`] interprets a content stream without drawing it and lists the text,
//! paths, images, forms and shadings it paints, each with the operators that paint it and the
//! state they are painted in. Text is also grouped into [`TextLine`]s, since producers often
//! show a line one word or letter at a time.
//!
//! [`PageContent::text_columns`] finds the paragraphs that the lines form, and
//! [`PageContent::paragraph_text`] reads one of them as a single run of text, with the places of
//! carets and selections in it. [`PageContent::corrected_columns`] joins and divides them where they
//! were found wrongly. [`PageContent::into_layout`] also finds tables, by the lines around
//! their cells or by how their text is aligned.
//!
//! Positions are in page space: the default user space of the page, before its `/Rotate`.
//!
//! A form XObject is one object of the content that paints it. [`PageContent::read_form`] lists
//! what the form itself paints. [`PageText`] searches the text of a page together with that of
//! its forms, line by line, and divides it into words. [`PageContent::find_in_paragraphs`] also
//! finds text that continues on the next line, for replacing it.
//!
//! [`PageReading`] is the content of a page in reading order, by the tags of the document or, where
//! there are none, by the paragraphs found.
//!
//! [`PageScan`] tells whether a page consists of a scan, and whether that has text to search.
#![deny(missing_docs)]
#![warn(unreachable_pub)]

mod aligned_table;
mod column_builder;
mod content_interpreter;
mod content_mark;
mod content_place;
mod content_reader;
mod font_substitution;
mod glyph_search;
mod graphics_state;
mod ligature;
mod line_builder;
mod line_placement;
mod list_marker;
mod page_audit;
mod page_content;
mod page_layout;
mod page_object;
mod page_reading;
mod page_scan;
mod page_text;
mod paragraph_builder;
mod paragraph_caret;
mod paragraph_correction;
mod paragraph_search;
mod paragraph_text;
mod placed_character;
mod reading_builder;
mod reading_detector;
mod reading_objects;
mod reading_order;
mod reading_text;
mod ruled_grid;
mod ruling_lines;
mod string_search;
mod text_line;
mod text_match;
mod text_object;
mod text_paragraph;
mod text_query;
mod text_table;
mod word_line;

pub use content_mark::ContentMark;
pub use content_place::ContentPlace;
pub use font_substitution::{FontSubstitution, SubstitutedFonts};
pub use graphics_state::ColorSource;
pub use list_marker::{ListMarker, ListMarkerKind};
pub use page_audit::{ContentFlaw, ContentFlawKind, PageAudit, TaggedArea};
pub use page_content::PageContent;
pub use page_layout::PageLayout;
pub use page_object::{ObjectScope, PageObject, PageObjectId, PageObjectKind, PathObject};
pub use page_reading::{
    PageReading, ReadingAnnotation, ReadingContent, ReadingImage, ReadingNode, ReadingOrigin,
    ReadingText, TextProperties,
};
pub use page_scan::PageScan;
pub use page_text::PageText;
pub use paragraph_caret::{Caret, CaretPosition};
pub use paragraph_correction::ParagraphCorrection;
pub use paragraph_search::{ParagraphId, ParagraphMatch, ParagraphSpan};
pub use paragraph_text::{ParagraphCharacter, ParagraphRow, ParagraphText, PlacedGlyph, RowExtent};
pub use text_line::{GlyphPosition, LineCharacter, TextLine, TextSpan};
pub use text_match::TextMatch;
pub use text_object::{TextFont, TextGlyph, TextObject};
pub use text_paragraph::{TextColumn, TextParagraph};
pub use text_query::TextQuery;
pub use text_table::{CellPlace, TableCell, TextTable};
pub use word_line::{PlacedWord, WordLine};
