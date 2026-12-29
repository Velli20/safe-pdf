//! Backend-neutral contracts for loading fonts, positioning PDF text, and rendering glyphs.
//!
#![deny(missing_docs)]

mod drawable_text;
pub mod error;
mod pdf_glyph_placement;
mod pdf_glyph_resolver;
mod pdf_text_decoder;
pub mod pdf_text_encoder;
mod pdf_text_host_font;
mod pdf_text_layout;
pub mod system;
pub mod text;
pub mod text_parameters;
pub mod text_position;
pub mod text_state;

pub use error::TextError;
pub use pdf_text_encoder::PdfTextEncoder;
pub use system::FontSystem;
