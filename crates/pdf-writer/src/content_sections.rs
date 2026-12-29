//! The parts of existing content that begin and end with an operator.

use std::{collections::BTreeSet, iter, ops::Range};

use pdf_content_stream_operators::variants::PdfOperatorVariant;

/// Where the parts of existing content are.
pub(crate) struct ContentSections {
    /// The number of operators.
    length: usize,
    /// Those between `q` and `Q`.
    groups: Vec<Range<usize>>,
    /// The text objects.
    text: Vec<Range<usize>>,
    /// The marked content.
    marked: Vec<MarkedSection>,
}

/// Marked content.
pub(crate) struct MarkedSection {
    /// Its operators, with those that begin and end it. When nothing ends it, this reaches beyond
    /// the last operator.
    pub(crate) operators: Range<usize>,
    /// Whether it belongs to a structure element or states its text, so that it can only be in
    /// the content once.
    pub(crate) is_tagged: bool,
}

impl MarkedSection {
    /// The operator that begins it and the one that ends it, if there is one among the `length`
    /// operators of the content.
    pub(crate) fn ends(&self, length: usize) -> impl Iterator<Item = usize> {
        let Range { start, end } = self.operators;
        let last = Some(end.saturating_sub(1)).filter(|last| *last < length);
        iter::once(start).chain(last)
    }
}

/// Whether `position`, which is between the operator with that index and the one before, is
/// between the first and the last of `operators`.
fn encloses(operators: &Range<usize>, position: usize) -> bool {
    operators.start < position && position < operators.end
}

impl ContentSections {
    /// Finds the sections of `operators`, of which those at `tagged` begin tagged content.
    pub(crate) fn read(operators: &[PdfOperatorVariant], tagged: &BTreeSet<usize>) -> Self {
        let length = operators.len();
        let unfinished = |start: usize| start..length.saturating_add(1);
        let mut sections = Self {
            length,
            groups: Vec::new(),
            text: Vec::new(),
            marked: Vec::new(),
        };
        // The indices of those that have not ended.
        let mut open_groups = Vec::new();
        let mut open_marked = Vec::new();
        let mut is_in_text = false;
        for (index, operator) in operators.iter().enumerate() {
            let after = index.saturating_add(1);
            match operator {
                PdfOperatorVariant::SaveGraphicsState => {
                    open_groups.push(sections.groups.len());
                    sections.groups.push(unfinished(index));
                }
                PdfOperatorVariant::RestoreGraphicsState => {
                    let group = open_groups.pop();
                    if let Some(group) = group.and_then(|group| sections.groups.get_mut(group)) {
                        group.end = after;
                    }
                }
                PdfOperatorVariant::BeginText if !is_in_text => {
                    is_in_text = true;
                    sections.text.push(unfinished(index));
                }
                PdfOperatorVariant::EndText if is_in_text => {
                    is_in_text = false;
                    if let Some(text) = sections.text.last_mut() {
                        text.end = after;
                    }
                }
                PdfOperatorVariant::BeginMarkedContent { .. }
                | PdfOperatorVariant::BeginMarkedContentWithProps(_) => {
                    open_marked.push(sections.marked.len());
                    sections.marked.push(MarkedSection {
                        operators: unfinished(index),
                        is_tagged: tagged.contains(&index),
                    });
                }
                PdfOperatorVariant::EndMarkedContent => {
                    let marked = open_marked.pop();
                    if let Some(marked) = marked.and_then(|marked| sections.marked.get_mut(marked))
                    {
                        marked.operators.end = after;
                    }
                }
                _ => {}
            }
        }
        sections
    }

    /// The operators from the `q` with the index `save` to its `Q`, or to the end without one.
    pub(crate) fn group(&self, save: usize) -> Option<Range<usize>> {
        let found = self.groups.binary_search_by_key(&save, |group| group.start);
        let group = self.groups.get(found.ok()?)?;
        Some(group.start..group.end.min(self.length))
    }

    /// The marked content around `position`, from the outside to the inside.
    pub(crate) fn marked_around(&self, position: usize) -> impl Iterator<Item = &MarkedSection> {
        self.marked
            .iter()
            .filter(move |section| encloses(&section.operators, position))
    }

    /// The first place from `position` on that is outside of text objects and tagged content.
    pub(crate) fn place_after(&self, position: usize) -> usize {
        self.outside(position, |section| section.end.min(self.length))
    }

    /// The last place up to `position` that is outside of text objects and tagged content.
    pub(crate) fn place_before(&self, position: usize) -> usize {
        self.outside(position, |section| section.start)
    }

    /// Goes from `position` to the `edge` of the sections around it that are not divided, until
    /// there is none.
    fn outside(&self, mut position: usize, edge: impl Fn(&Range<usize>) -> usize) -> usize {
        loop {
            let tagged = self.marked.iter().filter(|section| section.is_tagged);
            let tagged = tagged.map(|section| &section.operators);
            let mut edges = self
                .text
                .iter()
                .chain(tagged)
                .filter(|section| encloses(section, position))
                .map(&edge);
            match edges.find(|edge| *edge != position) {
                Some(edge) => position = edge,
                None => return position,
            }
        }
    }
}
