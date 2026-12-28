//! Annotations that mark text.

use pdf_graphics::color::Color;
use serde::{Deserialize, Serialize};

use crate::{
    kind::AnnotationKind,
    metadata::{AnnotationFlags, AnnotationMetadata},
    models::{AnnotationContent, NewAnnotation, PageIndex, Quad},
    style::ResolvedStyle,
};

/// A way to mark text.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TextMarkup {
    /// A translucent fill of the whole area.
    Highlight,
    /// A line along the bottom.
    Underline,
    /// A zigzag along the bottom.
    Squiggly,
    /// A line through the middle.
    StrikeOut,
}

impl TextMarkup {
    /// An annotation that marks the areas `quads` of `page` in `color`, on screen and in print.
    ///
    /// The corners of each quad run top-left, top-right, bottom-right, bottom-left as the text is
    /// read, which places the lines of all kinds but highlights.
    #[must_use]
    pub fn annotation(
        self,
        page: PageIndex,
        quads: Vec<Quad>,
        color: Color,
        opacity: f32,
    ) -> NewAnnotation {
        NewAnnotation {
            metadata: AnnotationMetadata {
                flags: AnnotationFlags::PRINT,
                ..AnnotationMetadata::default()
            },
            page,
            content: AnnotationContent {
                bounds: None,
                style: ResolvedStyle {
                    color,
                    opacity,
                    ..ResolvedStyle::default()
                },
                text: String::new(),
                payload: match self {
                    Self::Highlight => AnnotationKind::Highlight(quads),
                    Self::Underline => AnnotationKind::Underline(quads),
                    Self::Squiggly => AnnotationKind::Squiggly(quads),
                    Self::StrikeOut => AnnotationKind::StrikeOut(quads),
                },
            },
        }
    }
}
