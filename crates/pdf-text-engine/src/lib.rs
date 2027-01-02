//! Backend-neutral contracts for loading fonts, positioning PDF text, and rendering glyphs.
//!
#![deny(missing_docs)]

mod declared_widths;
mod drawable_text;
pub mod error;
mod fallback_fonts;
mod loaded_font;
mod missing_characters;
mod offered_fonts;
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
mod wanted_font;

pub use error::TextError;
pub use fallback_fonts::FallbackFont;
pub use missing_characters::MissingCharacters;
pub use pdf_text_encoder::PdfTextEncoder;
pub use system::FontSystem;
pub use wanted_font::WantedFont;
