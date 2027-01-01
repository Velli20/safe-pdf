//! The spacing of text in a redacted content stream.
//!
//! The spacing that justifies a line follows from the widths of all its words. When a word is
//! removed, the spacing would still tell how wide it was. So operators that set spacing are not
//! copied; each text that keeps its place sets what it needs.

use pdf_content_stream_operators::variants::PdfOperatorVariant as Operator;

/// How characters are spaced.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct TextSpacing {
    /// The space after each character.
    character: f32,
    /// The additional space after each space.
    word: f32,
    /// The horizontal scaling, as a percentage.
    scale: f32,
}

impl TextSpacing {
    /// No additional space.
    pub(crate) const NATURAL: Self = Self {
        character: 0.0,
        word: 0.0,
        scale: 100.0,
    };

    /// Changes it as `operator` does. Returns whether that is all that `operator` is for.
    pub(crate) fn follow(&mut self, operator: &Operator) -> bool {
        match operator {
            Operator::SetCharacterSpacing { spacing } => self.character = *spacing,
            Operator::SetWordSpacing { spacing } => self.word = *spacing,
            Operator::SetHorizontalScaling { scale } => self.scale = *scale,
            Operator::SetSpacingMoveShowText {
                word_spacing,
                char_spacing,
                ..
            } => {
                self.word = *word_spacing;
                self.character = *char_spacing;
                return false;
            }
            _ => return false,
        }
        true
    }

    /// The operators that change `current` to it.
    pub(crate) fn operators_after(self, current: Self) -> impl Iterator<Item = Operator> {
        let character = (self.character != current.character).then_some({
            Operator::SetCharacterSpacing {
                spacing: self.character,
            }
        });
        let word =
            (self.word != current.word).then_some(Operator::SetWordSpacing { spacing: self.word });
        let scale = (self.scale != current.scale)
            .then_some(Operator::SetHorizontalScaling { scale: self.scale });
        [character, word, scale].into_iter().flatten()
    }
}
