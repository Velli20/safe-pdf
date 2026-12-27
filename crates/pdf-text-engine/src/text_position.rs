//! Where text is shown next.

use pdf_graphics::{point::Point, transform::Transform};

/// The matrices of a text object, which positioning operators and shown text move.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TextPosition {
    /// The text matrix, which maps the next glyph into user space.
    pub matrix: Transform,
    /// The text line matrix, which positioning operators are relative to.
    pub line_matrix: Transform,
    /// The distance between lines, in unscaled text space units.
    pub leading: f32,
}

impl Default for TextPosition {
    fn default() -> Self {
        Self {
            matrix: Transform::identity(),
            line_matrix: Transform::identity(),
            leading: 0.0,
        }
    }
}

impl TextPosition {
    /// Starts a line offset from the start of the current one, as `Td` does.
    pub fn move_line_position(&mut self, tx: f32, ty: f32) {
        self.line_matrix
            .post_concat(&Transform::from_translate(tx, ty));
        self.matrix = self.line_matrix;
    }

    /// Replaces both matrices, as `Tm` does.
    pub fn set_matrices(&mut self, transform: Transform) {
        self.line_matrix = transform;
        self.matrix = transform;
    }

    /// Starts the line below the current one, as `T*` does.
    pub fn move_to_next_line(&mut self) {
        self.move_line_position(0.0, -self.leading);
    }

    /// Moves past shown text, which advanced the pen by `delta`.
    pub fn advance(&mut self, delta: Point) {
        self.matrix.post_translate(delta.x, delta.y);
    }
}
