//! The parts that a row of a changed paragraph consists of.

use unicode_bidi::{BidiInfo, Level};

use crate::{
    error::{WriteError, WriteResult},
    layout_character::SOFT_HYPHEN,
    layout_line::LineSpan,
    paragraph_flow::{FlowCluster, FlowContent, NewRun, ParagraphFlow},
    paragraph_style::Look,
    replacement_fonts::PreparedText,
    text_rewriter::RewriteContext,
};

/// Part of a row under construction.
pub(crate) struct RowPart<'a> {
    /// What it shows.
    pub(crate) content: FlowContent<'a, NewPart<'a>>,
    /// How far it moves what follows, in points.
    pub(crate) width: f32,
    /// Whether it is a space.
    pub(crate) is_space: bool,
    /// Its embedding level.
    level: Level,
}

impl RowPart<'_> {
    /// How much larger it is than before.
    pub(crate) fn scale(&self) -> f32 {
        match &self.content {
            FlowContent::Kept { look, .. } => look.scale,
            FlowContent::New(new) => new.run.look.scale,
            FlowContent::Gap => Look::UNCHANGED.scale,
        }
    }
}

/// Part of new text.
pub(crate) struct NewPart<'a> {
    /// What it is part of.
    pub(crate) run: &'a NewRun<'a>,
    /// The part.
    pub(crate) text: PreparedText,
}

/// The parts of a row in the order they are read in.
pub(crate) struct FlowRow<'a> {
    /// The parts up to the last one that is not a space.
    pub(crate) visible: Vec<RowPart<'a>>,
    /// The spaces after that.
    pub(crate) hanging: Vec<RowPart<'a>>,
    /// The embedding level of the paragraph.
    base: Level,
}

impl<'a> FlowRow<'a> {
    /// The width of the parts up to the last one that is not a space.
    pub(crate) fn visible_width(&self) -> f32 {
        self.visible.iter().map(|part| part.width).sum()
    }

    /// The largest change of size of what is visible.
    pub(crate) fn largest_scale(&self) -> f32 {
        let visible = self.visible.iter().filter(|part| !part.is_space);
        let largest = visible.map(RowPart::scale).reduce(f32::max);
        largest.unwrap_or(Look::UNCHANGED.scale)
    }

    /// Divides `space`, which can be negative, between the spaces between words.
    pub(crate) fn widen_spaces(&mut self, space: f32) {
        let mut spaces: Vec<_> = self
            .visible
            .iter_mut()
            .filter(|part| part.is_space)
            .collect();
        let count: f32 = spaces.iter().map(|_| 1.0).sum();
        for part in &mut spaces {
            part.width += space / count;
        }
    }

    /// All parts, from left to right.
    pub(crate) fn into_visual_order(self) -> impl Iterator<Item = RowPart<'a>> {
        let visible = self.visible.into_iter();
        // Spaces at the end are on the side that the paragraph is read towards.
        let base = self.base;
        let hanging = self.hanging.into_iter();
        let hanging = hanging.map(move |part| RowPart {
            level: base,
            ..part
        });
        let mut parts: Vec<_> = visible.chain(hanging).map(Some).collect();
        let levels = parts.iter().flatten().map(|part| part.level);
        let order = BidiInfo::reorder_visual(&levels.collect::<Vec<_>>());
        order
            .into_iter()
            .filter_map(move |position| parts.get_mut(position)?.take())
    }
}

impl<'a> ParagraphFlow<'a> {
    /// The index of the first cluster that starts at `position` or after it.
    fn cluster_at(&self, position: usize) -> usize {
        let clusters = &self.clusters;
        clusters.partition_point(|cluster| cluster.range.start < position)
    }

    /// The glyph for the hyphen of a line that ends at the soft hyphen at `position`.
    pub(crate) fn hyphen_at(&self, position: usize) -> Option<RowPart<'_>> {
        let index = self.cluster_at(position);
        let FlowContent::Kept { glyph, look, shift } = self.clusters.get(index)?.content else {
            return None;
        };
        // It follows the word it divides.
        let word = index
            .checked_sub(1)
            .and_then(|word| self.clusters.get(word));
        Some(RowPart {
            content: FlowContent::Kept { glyph, look, shift },
            width: look.scale * (glyph.end.x - glyph.start.x),
            is_space: false,
            level: word.map_or(self.base, |word| self.level_of(word)),
        })
    }

    /// The row that `line` becomes.
    ///
    /// # Errors
    /// Fails when new text cannot be shown.
    pub(crate) fn row(
        &self,
        line: &LineSpan,
        context: &RewriteContext<'_>,
    ) -> WriteResult<FlowRow<'_>> {
        let clusters = self.cluster_at(line.range.start)..self.cluster_at(line.range.end);
        let clusters = self.clusters.get(clusters).unwrap_or_default();
        let mut parts = Vec::new();
        for clusters in clusters.chunk_by(|a, b| self.is_drawn_with(a, b)) {
            let (Some(first), Some(last)) = (clusters.first(), clusters.last()) else {
                continue;
            };
            let text = self.text.get(first.range.start..last.range.end);
            let text = text.unwrap_or_default();
            // A word that was divided before is whole again.
            if text.chars().eq([SOFT_HYPHEN]) {
                continue;
            }
            let level = self.level_of(first);
            let mut width = first.width;
            let content = match first.content {
                FlowContent::Kept { glyph, look, shift } => {
                    FlowContent::Kept { glyph, look, shift }
                }
                FlowContent::Gap => FlowContent::Gap,
                FlowContent::New(run) => {
                    let run = self.runs.get(run).ok_or(WriteError::UnknownText)?;
                    let text =
                        run.fonts
                            .prepare(&run.font, text, run.direction(level), context.assets)?;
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
                level,
            });
        }
        if line.is_hyphenated {
            parts.extend(self.hyphen_at(line.range.end));
        }
        let last = parts.iter().rposition(|part| !part.is_space);
        let mut hanging = parts.split_off(last.map_or(0, |last| last.saturating_add(1)));
        if !line.is_last {
            // Spaces are only added between words.
            hanging.retain(|part| !matches!(part.content, FlowContent::New(_)));
        }
        Ok(FlowRow {
            visible: parts,
            hanging,
            base: self.base,
        })
    }

    /// Whether `next`, the cluster after `cluster`, is part of the same word of new text.
    fn is_drawn_with(&self, cluster: &FlowCluster<'_>, next: &FlowCluster<'_>) -> bool {
        let FlowContent::New(run) = cluster.content else {
            return false;
        };
        if !matches!(next.content, FlowContent::New(next) if next == run) {
            return false;
        }
        if cluster.is_space || next.is_space {
            return false;
        }
        // Text from top to bottom can have to be placed glyph by glyph.
        let level = self.level_of(cluster);
        let run = self.runs.get(run);
        let is_placed_apart = run.is_none_or(NewRun::is_placed_apart);
        level == self.level_of(next) && !is_placed_apart
    }
}
