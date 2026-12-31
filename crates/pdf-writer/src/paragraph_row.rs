//! The parts that a row of a changed paragraph consists of.

use crate::{
    error::{WriteError, WriteResult},
    layout_character::SOFT_HYPHEN,
    layout_line::LineSpan,
    paragraph_flow::{FlowCluster, FlowContent, NewRun, ParagraphFlow},
    replacement_fonts::PreparedText,
    text_rewriter::RewriteContext,
};

/// Part of a row under construction.
pub(crate) struct RowPart<'a> {
    /// What it shows.
    pub(crate) content: FlowContent<NewPart<'a>>,
    /// How far it moves what follows, in points.
    pub(crate) width: f32,
    /// Whether it is a space.
    pub(crate) is_space: bool,
}

/// Part of new text.
pub(crate) struct NewPart<'a> {
    /// What it is part of.
    pub(crate) run: &'a NewRun<'a>,
    /// The part.
    pub(crate) text: PreparedText,
}

impl ParagraphFlow<'_> {
    /// The index of the first cluster that starts at `position` or after it.
    fn cluster_at(&self, position: usize) -> usize {
        let clusters = &self.clusters;
        clusters.partition_point(|cluster| cluster.range.start < position)
    }

    /// The glyph for the hyphen of a line that ends at the soft hyphen at `position`.
    pub(crate) fn hyphen_at(&self, position: usize) -> Option<RowPart<'_>> {
        match self.clusters.get(self.cluster_at(position))?.content {
            FlowContent::Kept { glyph, shift } => Some(RowPart {
                content: FlowContent::Kept { glyph, shift },
                width: glyph.end.x - glyph.start.x,
                is_space: false,
            }),
            _ => None,
        }
    }

    /// The parts that `line` consists of.
    ///
    /// # Errors
    /// Fails when new text cannot be shown.
    pub(crate) fn row_parts(
        &self,
        line: &LineSpan,
        context: &RewriteContext<'_>,
    ) -> WriteResult<Vec<RowPart<'_>>> {
        let clusters = self.cluster_at(line.range.start)..self.cluster_at(line.range.end);
        let clusters = self.clusters.get(clusters).unwrap_or_default();
        let mut parts = Vec::new();
        for clusters in clusters.chunk_by(FlowCluster::is_drawn_with) {
            let (Some(first), Some(last)) = (clusters.first(), clusters.last()) else {
                continue;
            };
            let text = self.text.get(first.range.start..last.range.end);
            let text = text.unwrap_or_default();
            // A word that was divided before is whole again.
            if text.chars().eq([SOFT_HYPHEN]) {
                continue;
            }
            let mut width = first.width;
            let content = match first.content {
                FlowContent::Kept { glyph, shift } => FlowContent::Kept { glyph, shift },
                FlowContent::Gap => FlowContent::Gap,
                FlowContent::New(run) => {
                    let run = self.runs.get(run).ok_or(WriteError::UnknownText)?;
                    let text = run.fonts.prepare(&run.font, text, context.assets)?;
                    if !first.is_space {
                        width = text.width * run.scale;
                    }
                    FlowContent::New(NewPart { run, text })
                }
            };
            parts.push(RowPart {
                content,
                width,
                is_space: first.is_space,
            });
        }
        if line.is_hyphenated {
            parts.extend(self.hyphen_at(line.range.end));
        }
        Ok(parts)
    }
}

impl FlowCluster {
    /// Whether `next`, the cluster after this one, is part of the same word of new text.
    fn is_drawn_with(&self, next: &Self) -> bool {
        let is_same_run = matches!(
            (self.content, next.content),
            (FlowContent::New(run), FlowContent::New(next)) if run == next
        );
        is_same_run && !self.is_space && !next.is_space
    }
}
