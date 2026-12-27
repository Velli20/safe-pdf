//! What a page draws, as objects that can be selected and changed.
//!
//! [`PageContent::read`] interprets a content stream without drawing it and lists the text,
//! paths, images, forms and shadings it paints, each with the operators that paint it and the
//! state they are painted in. Text is also grouped into [`TextLine`]s, since producers often
//! show a line one word or letter at a time.
//!
//! Positions are in page space: the default user space of the page, before its `/Rotate`.
//!
//! The content of a form XObject is not listed: a form is one object.
#![deny(missing_docs)]
#![warn(unreachable_pub)]

mod content_interpreter;
mod graphics_state;
mod line_builder;
mod page_content;
mod page_object;
mod text_line;
mod text_object;

pub use graphics_state::ColorSource;
pub use page_content::PageContent;
pub use page_object::{ObjectScope, PageObject, PageObjectId, PageObjectKind, PathObject};
pub use text_line::{GlyphPosition, LineCharacter, TextLine, TextSpan};
pub use text_object::{TextFont, TextGlyph, TextObject};
