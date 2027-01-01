//! The text of a content stream without what is removed.

use pdf_content_stream_operators::{PdfTextItem, variants::PdfOperatorVariant as Operator};
use pdf_object_reader::inline_bytes::InlineBytes;

use crate::{
    redaction_layout::PlacedCodes, redaction_spacing::TextSpacing, redaction_walk::ContentWalk,
};

impl ContentWalk<'_> {
    /// Copies operators that show or position text. Returns whether `operator` is one.
    pub(crate) fn change_text(&mut self, index: usize, operator: &Operator) -> bool {
        if matches!(operator, Operator::BeginText) {
            self.text = Some(index);
        }
        let is_placed = self.placed_texts.contains(&self.text);
        if matches!(operator, Operator::EndText) {
            self.text = None;
        }
        if self.placed_texts.is_empty() {
            return false;
        }
        if self.follow_spacing(operator) {
            return true;
        }
        let shows = operator.shown_text().is_some();
        if !is_placed && (shows || matches!(operator, Operator::InvokeXObject { .. })) {
            // Forms inherit it.
            self.write_spacing(self.state().spacing);
        }
        if !is_placed {
            return false;
        }
        match operator {
            // Every text states its own position instead.
            Operator::MoveTextPosition { .. }
            | Operator::SetTextMatrix { .. }
            | Operator::MoveToNextLine => return true,
            Operator::MoveTextPositionAndSetLeading { ty, .. } => {
                self.output.push(Operator::SetLeading { leading: -ty });
                return true;
            }
            _ => {}
        }
        let Some(items) = operator.shown_text() else {
            return false;
        };
        let object = self.painted.get(&index).copied();
        let Some((object, text)) = object.and_then(|object| Some((object, object.text()?))) else {
            // It only moves the position.
            return true;
        };
        match self.rows.objects.get(&object.id) {
            Some(placed) => self.show_placed(placed),
            None => {
                self.write_spacing(self.state().spacing);
                self.output.push(Operator::SetTextMatrix {
                    matrix: text.start.matrix,
                });
                self.output.push(Operator::ShowTextArray {
                    elements: items.to_vec(),
                });
            }
        }
        true
    }

    /// Notes the spacing that `operator` sets. Returns whether it does nothing else.
    fn follow_spacing(&mut self, operator: &Operator) -> bool {
        let Some(state) = self.states.last_mut() else {
            return false;
        };
        state.spacing.follow(operator)
    }

    /// Sets `spacing` unless it is set.
    fn write_spacing(&mut self, spacing: TextSpacing) {
        if let Some(state) = self.states.last_mut() {
            let changes = spacing.operators_after(state.written_spacing);
            self.output.extend(changes);
            state.written_spacing = spacing;
        }
    }

    /// Shows what stays of a text in its new places.
    fn show_placed(&mut self, placed: &[PlacedCodes]) {
        if placed.is_empty() {
            return;
        }
        self.write_spacing(TextSpacing::NATURAL);
        for PlacedCodes { matrix, codes } in placed {
            let text = PdfTextItem::Text(InlineBytes::from_bytes(codes));
            self.output.extend([
                Operator::SetTextMatrix { matrix: *matrix },
                Operator::ShowText { text },
            ]);
        }
    }
}
