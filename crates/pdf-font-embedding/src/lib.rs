//! Fonts embedded in documents, and text shaped with them.
//!
//! - [`FontSet`] holds the fonts of a document. It loads their programs, shapes text, and
//!   writes each font reduced to the glyphs used.
//! - [`ShapedText`] is text as positioned glyphs of one font and size.
//! - [`GlyphUsage`] records what the glyphs drawn stand for, which keeps text searchable.
//! - [`GlyphlessFont`] is a font without outlines, for text that is found but not seen.
//! - [`StandardFont`] is a font that viewers supply, which is not embedded.
//!
//! The outlines are reduced by `pdf-font-subset`.
#![deny(missing_docs)]
#![warn(unreachable_pub)]

mod embedded_font;
mod error;
mod font_descriptor;
mod font_file;
mod font_program;
mod glyph_usage;
mod glyphless_font;
mod shaped_text;
mod standard_font;
mod to_unicode_writer;

pub use embedded_font::{EmbeddedFont, FontSet};
pub use error::{FontEmbeddingError, FontEmbeddingResult};
pub use font_program::{FontProgram, GLYPH_SPACE_UNITS, LineExtents};
pub use glyph_usage::GlyphUsage;
pub use glyphless_font::{GlyphlessFont, GlyphlessGlyph};
pub use rustybuzz::Direction;
pub use shaped_text::{ShapedGlyph, ShapedText, TextCluster};
pub use standard_font::StandardFont;
