//! Collection of the operators of one content stream.

use std::iter;

use pdf_content_stream_operators::variants::PdfOperatorVariant;
use pdf_graphics::{
    bezier::elevate_quadratic,
    pdf_path::{PathVerb, PdfPath},
    point::Point,
};

use crate::{error::WriteResult, operator_encoder::OperatorEncoder};

/// The operators of a content stream under construction.
#[derive(Debug, Default)]
pub struct ContentBuilder {
    /// The operators, in drawing order.
    operators: Vec<PdfOperatorVariant>,
    /// The next unused marked-content identifier of the stream.
    #[expect(dead_code, reason = "not implemented yet")]
    next_marked_content: u32,
}

impl ContentBuilder {
    /// Appends an operator.
    pub fn push(&mut self, operator: PdfOperatorVariant) {
        self.operators.push(operator);
    }

    /// Appends an operator `count` times.
    pub(crate) fn push_repeated(&mut self, operator: &PdfOperatorVariant, count: usize) {
        self.operators
            .extend(iter::repeat_n(operator, count).cloned());
    }

    /// Appends the operators that construct `path`. PDF has no quadratic curves, so they are
    /// raised to cubic ones.
    pub fn append_path(&mut self, path: &PdfPath) {
        let mut subpath_start = Point::default();
        let mut current = Point::default();
        for verb in &path.verbs {
            match *verb {
                PathVerb::MoveTo { x, y } => {
                    current = Point::new(x, y);
                    subpath_start = current;
                    self.push(PdfOperatorVariant::MoveTo { x, y });
                }
                PathVerb::LineTo { x, y } => {
                    current = Point::new(x, y);
                    self.push(PdfOperatorVariant::LineTo { x, y });
                }
                PathVerb::CubicTo {
                    x1,
                    y1,
                    x2,
                    y2,
                    x3,
                    y3,
                } => {
                    current = Point::new(x3, y3);
                    self.push(PdfOperatorVariant::CurveTo {
                        x1,
                        y1,
                        x2,
                        y2,
                        x3,
                        y3,
                    });
                }
                PathVerb::QuadTo { x1, y1, x2, y2 } => {
                    let end = Point::new(x2, y2);
                    let [first, second] = elevate_quadratic(current, Point::new(x1, y1), end);
                    current = end;
                    self.push(PdfOperatorVariant::CurveTo {
                        x1: first.x,
                        y1: first.y,
                        x2: second.x,
                        y2: second.y,
                        x3: end.x,
                        y3: end.y,
                    });
                }
                PathVerb::Close => {
                    current = subpath_start;
                    self.push(PdfOperatorVariant::ClosePath);
                }
            }
        }
    }

    /// Allocates a marked-content identifier, unique within the stream.
    #[expect(dead_code, reason = "not implemented yet")]
    pub fn allocate_marked_content(&mut self) -> WriteResult<u32> {
        todo!("return the next identifier")
    }

    /// Writes the operators as content-stream bytes.
    ///
    /// # Errors
    /// Fails when an operand cannot be written.
    pub fn encode(&self) -> WriteResult<Vec<u8>> {
        let mut output = Vec::new();
        let mut encoder = OperatorEncoder::new(&mut output);
        for operator in &self.operators {
            encoder.write(operator)?;
        }
        Ok(output)
    }
}
