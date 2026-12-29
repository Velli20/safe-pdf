//! The text state that operators change between shown text.

use pdf_content_stream_operators::variants::PdfOperatorVariant;
use pdf_graphics::transform::Transform;

use crate::{text_parameters::TextParameters, text_position::TextPosition};

/// Where text is shown next, and the size and spacing it is shown with.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct TextState {
    /// Where text is shown next.
    pub position: TextPosition,
    /// The size and spacing of text.
    pub parameters: TextParameters,
}

impl TextState {
    /// Applies what `operator` does to this state before it shows any text.
    ///
    /// Operators that do not change it are ignored. So is the selection of a font: its size only
    /// takes effect with the font, which the caller loads.
    pub fn apply(&mut self, operator: &PdfOperatorVariant) {
        let Self {
            position,
            parameters,
        } = self;
        match operator {
            PdfOperatorVariant::BeginText => position.set_matrices(Transform::identity()),
            PdfOperatorVariant::MoveTextPosition { tx, ty } => {
                position.move_line_position(*tx, *ty);
            }
            PdfOperatorVariant::MoveTextPositionAndSetLeading { tx, ty } => {
                position.leading = -*ty;
                position.move_line_position(*tx, *ty);
            }
            PdfOperatorVariant::SetTextMatrix { matrix } => position.set_matrices(*matrix),
            PdfOperatorVariant::MoveToNextLine
            | PdfOperatorVariant::MoveNextLineShowText { .. } => position.move_to_next_line(),
            PdfOperatorVariant::SetSpacingMoveShowText {
                word_spacing,
                char_spacing,
                ..
            } => {
                parameters.word_spacing = *word_spacing;
                parameters.character_spacing = *char_spacing;
                position.move_to_next_line();
            }
            PdfOperatorVariant::SetCharacterSpacing { spacing } => {
                parameters.character_spacing = *spacing;
            }
            PdfOperatorVariant::SetWordSpacing { spacing } => parameters.word_spacing = *spacing,
            // The scaling is given as a percentage.
            PdfOperatorVariant::SetHorizontalScaling { scale } => {
                parameters.horizontal_scale = *scale / 100.0;
            }
            PdfOperatorVariant::SetLeading { leading } => position.leading = *leading,
            PdfOperatorVariant::SetTextRise { rise } => parameters.rise = *rise,
            _ => {}
        }
    }
}
