//! Export of documents to Markdown and Word.
//!
//! A [`DocumentReader`] reads pages into [`DocumentBlocks`]: headings, paragraphs, lists, tables and
//! images in the order they are read in. [`DocumentBlocks::to_markdown`] and
//! [`DocumentBlocks::to_word`] write them. The crate returns strings and bytes, and knows no files.
//!
//! The blocks do not tell where they come from, so other readers can fill them too, such as one that
//! uses the tags of a document.
//!
//! # What is a guess
//!
//! Pages only place glyphs, lines and images. What they mean is found from how they look:
//!
//! - A heading is a short text that is larger than most of the document, or bold on a row of its own.
//!   Its level follows from its size among the headings.
//! - A list consists of paragraphs that start with a bullet, or with numbers or letters that follow
//!   each other. Numbers such as `3.1.` stay in the text.
//! - Tables are found as
//!   [`PageContent::into_layout`](pdf_page_content::PageContent::into_layout) describes.
//! - Text at the top or bottom of pages that repeats on a third of them, and at least on three, is a
//!   page header or footer and left out. Numbers in it can differ.
//! - A paragraph that ends in the middle of a sentence continues in the next column or page.
//!
//! # What is left out
//!
//! Drawings, shadings, colors, fonts, links, annotations and form fields are not exported. An image
//! that covers a page with text is not either, as that of a scan with recognized text. Text in hidden
//! layers is exported.
#![deny(missing_docs)]
#![warn(unreachable_pub)]

mod document_block;
mod document_reader;
mod error;
mod exported_image;
mod heading_sizes;
mod image_collection;
mod list_builder;
mod list_label;
mod markdown_writer;
mod page_item;
mod page_reader;
mod page_space;
mod page_table;
mod reading_order;
mod repeated_items;
mod rich_text;
mod rich_text_reader;
mod word_numbering;
mod word_package;
mod word_parts;
mod word_writer;
mod xml_text;
mod zip_archive;

pub use document_block::{
    Block, DocumentBlocks, DocumentProperties, Heading, List, ListItem, Paragraph, PlacedImage,
    Table, TableCell,
};
pub use document_reader::DocumentReader;
pub use error::ExportError;
pub use exported_image::{ExportedImage, ImageFormat};
pub use list_label::{LabelPunctuation, LabelStyle, ListLabel};
pub use pdf_page_content::CellPlace;
pub use rich_text::{RichText, TextRun};
