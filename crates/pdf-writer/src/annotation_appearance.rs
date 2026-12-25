//! Generated annotation appearances.

use pdf_annotation_core::{fields::FieldKind, models::AnnotationContent};

use crate::{content_canvas::ContentCanvas, error::WriteResult};

/// Draws the appearance of an annotation, for viewers that do not generate their own.
#[expect(dead_code, reason = "not implemented yet")]
pub struct AnnotationAppearance<'a> {
    /// The annotation.
    content: &'a AnnotationContent,
    /// The value a widget displays.
    field: Option<&'a FieldKind>,
}

#[expect(dead_code, reason = "not implemented yet")]
impl<'a> AnnotationAppearance<'a> {
    /// Creates the appearance of `content`, showing the value of `field` in a widget.
    #[must_use]
    pub fn new(content: &'a AnnotationContent, field: Option<&'a FieldKind>) -> Self {
        Self { content, field }
    }

    /// Draws the appearance in page coordinates.
    ///
    /// # Errors
    /// Fails when its text cannot be shaped.
    #[expect(unused_variables, reason = "not implemented yet")]
    pub fn draw(&self, canvas: &mut ContentCanvas<'_>) -> WriteResult<()> {
        todo!("draw by annotation kind, reusing the outlines of pdf_annotation_core::shapes")
    }
}
