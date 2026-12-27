//! Collection of the operators of one content stream.

use std::iter;

use pdf_content_stream_operators::variants::PdfOperatorVariant;
use pdf_graphics::{
    bezier::elevate_quadratic,
    pdf_path::{PathVerb, PdfPath},
    point::Point,
};

use crate::{
    color::{ColorSpec, ColorUse, SelectedColor},
    error::{WriteError, WriteResult},
    marked_page::{MarkedContent, MarkedPage},
    operator_encoder::OperatorEncoder,
    resource_builder::ResourceBuilder,
};

/// The operators of a content stream under construction.
#[derive(Debug, Default)]
pub(crate) struct ContentBuilder {
    /// The operators, in drawing order.
    operators: Vec<PdfOperatorVariant>,
    /// The page drawn on; `None` for content that can be drawn more than once.
    marked_page: Option<MarkedPage>,
}

impl ContentBuilder {
    /// Creates empty content, of the page `marked_page` unless it can be drawn more than once.
    pub(crate) fn new(marked_page: Option<MarkedPage>) -> Self {
        Self {
            operators: Vec::new(),
            marked_page,
        }
    }

    /// Appends an operator.
    pub(crate) fn push(&mut self, operator: PdfOperatorVariant) {
        self.operators.push(operator);
    }

    /// The operators so far.
    pub(crate) fn operators(&self) -> &[PdfOperatorVariant] {
        &self.operators
    }

    /// Appends copies of `operators`.
    pub(crate) fn extend_from_slice(&mut self, operators: &[PdfOperatorVariant]) {
        self.operators.extend_from_slice(operators);
    }

    /// Appends an operator `count` times.
    pub(crate) fn push_repeated(&mut self, operator: &PdfOperatorVariant, count: usize) {
        self.operators
            .extend(iter::repeat_n(operator, count).cloned());
    }

    /// Selects `color`, naming what it uses in `resources`.
    pub(crate) fn select_color(
        &mut self,
        color: &ColorSpec,
        usage: ColorUse,
        resources: &mut ResourceBuilder,
    ) {
        let SelectedColor { space, operands } = color.select(resources);
        let [space, color] = match usage {
            ColorUse::Fill => [
                PdfOperatorVariant::SetNonStrokingColorSpace { name: space },
                PdfOperatorVariant::SetNonStrokingColor(operands),
            ],
            ColorUse::Stroke => [
                PdfOperatorVariant::SetStrokeColorSpace { name: space },
                PdfOperatorVariant::SetStrokingColor(operands),
            ],
        };
        self.push(space);
        self.push(color);
    }

    /// Appends the operators that construct `path`. PDF has no quadratic curves, so they are
    /// raised to cubic ones.
    pub(crate) fn append_path(&mut self, path: &PdfPath) {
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

    /// Allocates a marked-content identifier, unique within the page.
    ///
    /// # Errors
    /// Fails when the content is not that of a page.
    pub(crate) fn mark(&mut self) -> WriteResult<MarkedContent> {
        self.marked_page
            .as_mut()
            .ok_or(WriteError::TaggedOutsidePage)?
            .mark()
    }

    /// What was marked so far.
    pub(crate) fn marked(&self) -> &[MarkedContent] {
        self.marked_page.as_ref().map_or(&[], |page| &page.added)
    }

    /// Writes the operators as content-stream bytes.
    ///
    /// # Errors
    /// Fails when an operand cannot be written.
    pub(crate) fn encode(&self) -> WriteResult<Vec<u8>> {
        let mut output = Vec::new();
        let mut encoder = OperatorEncoder::new(&mut output);
        for operator in &self.operators {
            encoder.write(operator)?;
        }
        Ok(output)
    }
}
