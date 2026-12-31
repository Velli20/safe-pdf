//! The patterns that a redacted content stream still paints with.

use std::collections::BTreeSet;

use pdf_content_stream_operators::variants::PdfOperatorVariant as Operator;

/// Finds the operators that select a pattern for nothing. The picture of a pattern can be all that
/// was in an area, and stays in the document while something selects it.
#[derive(Debug, Default)]
pub(crate) struct PatternUses {
    /// The current colors, and those to return to.
    states: Vec<SelectedColors>,
    /// The operators whose color something is painted with.
    used: BTreeSet<usize>,
}

/// The operators that selected the current colors.
#[derive(Debug, Clone, Copy, Default)]
struct SelectedColors {
    /// The one for filling.
    fill: Option<usize>,
    /// The one for stroking.
    stroke: Option<usize>,
}

impl PatternUses {
    /// Removes the operators from `operators` that select a pattern for nothing.
    pub(crate) fn retain_used(mut self, operators: &mut Vec<Operator>) {
        self.states.push(SelectedColors::default());
        for (index, operator) in operators.iter().enumerate() {
            self.follow(index, operator);
        }
        let mut index = 0_usize;
        operators.retain(|operator| {
            let is_used = self.used.contains(&index);
            index = index.saturating_add(1);
            is_used || !selects_pattern(operator)
        });
    }

    /// Notes what the operator at `index` selects or uses.
    fn follow(&mut self, index: usize, operator: &Operator) {
        let current = self.states.last().copied().unwrap_or_default();
        match operator {
            Operator::SaveGraphicsState => self.states.push(current),
            Operator::RestoreGraphicsState => {
                self.states.pop();
            }
            Operator::SetNonStrokingColor(_) => self.select(SelectedColors {
                fill: Some(index),
                ..current
            }),
            Operator::SetStrokingColor(_) => self.select(SelectedColors {
                stroke: Some(index),
                ..current
            }),
            Operator::FillPathNonZero | Operator::FillPathEvenOdd => {
                self.used.extend(current.fill);
            }
            Operator::StrokePath | Operator::CloseStrokePath => self.used.extend(current.stroke),
            Operator::FillAndStrokePathNonZero
            | Operator::FillAndStrokePathEvenOdd
            | Operator::CloseFillAndStrokePathNonZero
            | Operator::CloseFillAndStrokePathEvenOdd
            | Operator::InvokeXObject { .. }
            | Operator::InlineImage(_) => {
                self.used.extend(current.fill);
                self.used.extend(current.stroke);
            }
            _ if operator.shown_text().is_some() => {
                self.used.extend(current.fill);
                self.used.extend(current.stroke);
            }
            _ => {}
        }
    }

    /// Makes `colors` the current ones.
    fn select(&mut self, colors: SelectedColors) {
        if let Some(current) = self.states.last_mut() {
            *current = colors;
        }
    }
}

/// Whether `operator` selects a pattern.
fn selects_pattern(operator: &Operator) -> bool {
    match operator {
        Operator::SetStrokingColor(color) | Operator::SetNonStrokingColor(color) => {
            color.pattern.is_some()
        }
        _ => false,
    }
}
