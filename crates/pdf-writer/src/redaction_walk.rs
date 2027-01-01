//! The operators of a content stream without what is removed.

use std::collections::{BTreeMap, BTreeSet};

use pdf_content_stream_operators::{
    color_operators::ColorOperands, variants::PdfOperatorVariant as Operator,
};
use pdf_graphics::{pdf_path::PdfPath, quad::Quad, transform::Transform};
use pdf_object_reader::{dictionary::Dictionary, object_variant::ObjectVariant, pdf_name::PdfName};
use pdf_page_content::{PageObject, PageObjectId, PageObjectKind};

use crate::{
    edited_document::EditedDocument,
    error::WriteResult,
    redaction_content::RedactedPart,
    redaction_findings::RedactionFindings,
    redaction_layout::RedactedRows,
    redaction_paint::PaintCheck,
    redaction_patterns::PatternUses,
    redaction_removals::NodeRemovals,
    redaction_report::RedactionProblem,
    redaction_request::ContentTargets,
    redaction_sequences::{MarkedSequence, without_texts},
    redaction_spacing::TextSpacing,
    redaction_tree::DrawnNode,
    resource_builder::{ResourceBuilder, ResourceCategory},
};

/// What is left of a content stream.
pub(crate) struct WalkedContent {
    /// The operators, which end in the state they start in.
    pub(crate) operators: Vec<Operator>,
    /// What they use.
    pub(crate) resources: ResourceBuilder,
    /// The marked content that something was removed from.
    pub(crate) touched: Vec<MarkedSequence>,
    /// Whether something was removed or replaced.
    pub(crate) is_changed: bool,
    /// Whether an area covered something but text.
    pub(crate) is_covered: bool,
}

/// The part of the graphics state that is kept track of.
#[derive(Debug, Clone, Copy)]
pub(crate) struct WalkState {
    /// Maps user space to page space.
    pub(crate) transform: Transform,
    /// The width of lines.
    pub(crate) line_width: f32,
    /// How text is spaced originally.
    pub(crate) spacing: TextSpacing,
    /// The spacing that the operators so far set.
    pub(crate) written_spacing: TextSpacing,
}

impl WalkState {
    /// The state in which content starts where `transform` places it.
    fn new(transform: Transform) -> Self {
        Self {
            transform,
            line_width: 1.0,
            spacing: TextSpacing::NATURAL,
            written_spacing: TextSpacing::NATURAL,
        }
    }
}

/// Copies the operators of a content stream without what is removed.
pub(crate) struct ContentWalk<'a> {
    /// The document.
    pub(crate) document: &'a mut EditedDocument,
    /// What was found.
    pub(crate) findings: &'a mut RedactionFindings,
    /// The content.
    pub(crate) node: &'a DrawnNode,
    /// What is removed.
    pub(crate) targets: ContentTargets<'a>,
    /// The glyphs and objects among it.
    pub(crate) removals: &'a NodeRemovals<'a>,
    /// The new places of the text around it.
    pub(crate) rows: &'a RedactedRows,
    /// What became of the streams that it draws.
    pub(crate) parts: &'a BTreeMap<usize, RedactedPart>,
    /// The objects by the operator that paints them.
    pub(crate) painted: BTreeMap<usize, &'a PageObject>,
    /// The operators that begin a text object in which text is placed anew; `None` for text outside
    /// of any.
    pub(crate) placed_texts: BTreeSet<Option<usize>>,
    /// The operator that began the current text object.
    pub(crate) text: Option<usize>,
    /// The current state, and those to return to.
    pub(crate) states: Vec<WalkState>,
    /// The path under construction.
    pub(crate) path: PdfPath,
    /// The operators that constructed it.
    pub(crate) path_operators: Vec<Operator>,
    /// The operator that makes it the clip.
    pub(crate) clip: Option<Operator>,
    /// How many sequences of marked content are open.
    pub(crate) open_sequences: usize,
    /// The operators from which something was removed.
    pub(crate) touched: BTreeSet<usize>,
    /// The operators so far.
    pub(crate) output: Vec<Operator>,
    /// What they use.
    pub(crate) resources: ResourceBuilder,
    /// Whether something was replaced.
    pub(crate) is_changed: bool,
    /// Whether an area covered something but text.
    pub(crate) is_covered: bool,
}

impl<'a> ContentWalk<'a> {
    /// Starts at the first operator of the content from which `removals` are made.
    pub(crate) fn new(
        document: &'a mut EditedDocument,
        findings: &'a mut RedactionFindings,
        targets: ContentTargets<'a>,
        removals: &'a NodeRemovals<'a>,
        rows: &'a RedactedRows,
        parts: &'a BTreeMap<usize, RedactedPart>,
    ) -> Self {
        let node = removals.node;
        let painted: BTreeMap<usize, &PageObject> = node
            .content
            .objects
            .iter()
            .map(|object| (object.operators.end.saturating_sub(1), object))
            .collect();
        let mut walk = Self {
            document,
            findings,
            node,
            targets,
            removals,
            rows,
            parts,
            painted,
            placed_texts: BTreeSet::new(),
            text: None,
            states: vec![WalkState::new(node.content.place.transform)],
            path: PdfPath::default(),
            path_operators: Vec::new(),
            clip: None,
            open_sequences: 0,
            touched: BTreeSet::new(),
            output: vec![Operator::SaveGraphicsState],
            resources: node.resources.clone(),
            is_changed: false,
            is_covered: false,
        };
        walk.find_placed_texts();
        walk.find_touched();
        walk
    }

    /// Finds the text objects in which text is placed anew.
    fn find_placed_texts(&mut self) {
        let mut text = None;
        for (index, operator) in self.node.content.stream.operators.iter().enumerate() {
            match operator {
                Operator::BeginText => text = Some(index),
                Operator::EndText => text = None,
                _ => {}
            }
            let object = self.painted.get(&index);
            if object.is_some_and(|object| self.rows.objects.contains_key(&object.id)) {
                self.placed_texts.insert(text);
            }
        }
    }

    /// Finds the operators whose text or drawn stream has something removed, which is known before
    /// the walk. What marked content states has to be left out where it begins.
    fn find_touched(&mut self) {
        let glyphs = self.removals.glyphs.keys().map(|glyph| glyph.object);
        let removed: BTreeSet<PageObjectId> = glyphs
            .chain(self.removals.objects.iter().copied())
            .collect();
        for (index, object) in &self.painted {
            let is_in_area = object.bounds.is_some_and(|bounds| {
                let corners = Quad::from(bounds).corners;
                self.targets
                    .areas
                    .iter()
                    .any(|area| area.overlaps(&corners))
            });
            let is_drawn = !matches!(object.kind, PageObjectKind::Text(_) | PageObjectKind::Form);
            if removed.contains(&object.id) || (is_drawn && is_in_area) {
                self.touched.insert(*index);
            }
        }
        let parts = self.parts.iter();
        let parts = parts.filter(|(_, part)| part.has_removals);
        self.touched.extend(parts.map(|(index, _)| *index));
    }

    /// Copies all operators.
    ///
    /// # Errors
    /// Fails when something they use cannot be read or written.
    pub(crate) fn run(mut self) -> WriteResult<WalkedContent> {
        self.is_changed = !self.removals.is_empty();
        for (index, operator) in self.node.content.stream.operators.iter().enumerate() {
            if self.construct_path(operator)
                || self.end_path(index, operator)
                || self.change_text(index, operator)
            {
                continue;
            }
            self.change_state(index, operator)?;
        }
        if self.is_changed {
            PatternUses::default().retain_used(&mut self.output);
        }
        if self.text.is_some() {
            self.output.push(Operator::EndText);
        }
        for _ in 0..self.open_sequences {
            self.output.push(Operator::EndMarkedContent);
        }
        // One for the state saved at the start, and one for each that was never restored.
        for _ in &self.states {
            self.output.push(Operator::RestoreGraphicsState);
        }
        let touched = self.touched_sequences().cloned().collect();
        Ok(WalkedContent {
            operators: self.output,
            resources: self.resources,
            touched,
            is_changed: self.is_changed,
            is_covered: self.is_covered,
        })
    }

    /// The marked content that something was removed from.
    fn touched_sequences(&self) -> impl Iterator<Item = &'a MarkedSequence> + '_ {
        self.removals.sequences.iter().filter(|sequence| {
            let mut touched = self.touched.range(sequence.operators.clone());
            touched.next().is_some()
        })
    }

    /// The current state.
    pub(crate) fn state(&self) -> WalkState {
        let transform = self.node.content.place.transform;
        let state = self.states.last().copied();
        state.unwrap_or_else(|| WalkState::new(transform))
    }

    /// Whether `object` is removed as a whole.
    pub(crate) fn is_removed(&self, object: &PageObject) -> bool {
        self.removals.objects.contains(&object.id)
    }

    /// Copies the other operators, with new names for what was replaced.
    fn change_state(&mut self, index: usize, operator: &Operator) -> WriteResult<()> {
        let mut operator = operator.clone();
        match &mut operator {
            Operator::SaveGraphicsState => self.states.push(self.state()),
            Operator::RestoreGraphicsState => {
                if self.states.len() < 2 {
                    // Nothing was saved, and the state saved at the start has to stay.
                    return Ok(());
                }
                self.states.pop();
            }
            Operator::ConcatMatrix { matrix } => {
                if let Some(state) = self.states.last_mut() {
                    state.transform.post_concat(matrix);
                }
            }
            Operator::SetLineWidth { width } => {
                if let Some(state) = self.states.last_mut() {
                    state.line_width = *width;
                }
            }
            Operator::SetGraphicsStateFromDict { dict_name } => {
                self.select_state(index, dict_name)?;
            }
            Operator::SetStrokingColor(color) | Operator::SetNonStrokingColor(color) => {
                self.select_pattern(index, color);
            }
            Operator::BeginMarkedContent { .. } => {
                self.open_sequences = self.open_sequences.saturating_add(1);
            }
            Operator::BeginMarkedContentWithProps(begin) => {
                self.open_sequences = self.open_sequences.saturating_add(1);
                let mut touched = self.touched_sequences();
                if touched.any(|sequence| sequence.operators.start == index) {
                    *begin = without_texts(begin, &self.node.resources, &self.document.reader());
                }
            }
            Operator::EndMarkedContent => {
                if self.open_sequences == 0 {
                    return Ok(());
                }
                self.open_sequences = self.open_sequences.saturating_sub(1);
            }
            Operator::InvokeXObject { name } => {
                if !self.draw_external(index, name)? {
                    return Ok(());
                }
            }
            Operator::InlineImage(_) => {
                if self.removes_inline_image(index) {
                    self.is_changed = true;
                    let removed = &mut self.findings.report.removed_images;
                    *removed = removed.saturating_add(1);
                    return Ok(());
                }
            }
            Operator::PaintShading { name } => {
                if !self.keeps_shading(index, name) {
                    self.is_changed = true;
                    return Ok(());
                }
            }
            _ => {}
        }
        self.output.push(operator);
        Ok(())
    }

    /// Keeps track of the graphics state `name`, and uses a copy of it when its mask was replaced.
    fn select_state(&mut self, index: usize, name: &mut PdfName) -> WriteResult<()> {
        let named = self
            .node
            .resources
            .get(ResourceCategory::GraphicsState, name);
        let Some(named) = named else {
            return Ok(());
        };
        let reader = self.document.reader();
        let mut entries: Dictionary = reader.read(named)?;
        if let Some(width) = reader.lenient::<f32>(&entries, b"LW")
            && let Some(state) = self.states.last_mut()
        {
            state.line_width = width;
        }
        let Some(mask) = self.parts.get(&index).and_then(|part| part.copy) else {
            return Ok(());
        };
        let mut masked: Dictionary = reader.required(&entries, b"SMask")?;
        masked.insert(b"G", ObjectVariant::Reference(mask));
        entries.insert(b"SMask", ObjectVariant::Dictionary(masked));
        let state = ObjectVariant::Dictionary(entries);
        *name = self.resources.add(ResourceCategory::GraphicsState, state);
        Ok(())
    }

    /// Selects the copy of a tiling pattern, if there is one.
    fn select_pattern(&mut self, index: usize, color: &mut ColorOperands) {
        if let Some(name) = &mut color.pattern
            && let Some(copy) = self.parts.get(&index).and_then(|part| part.copy)
        {
            let copy = ObjectVariant::Reference(copy);
            *name = self.resources.add(ResourceCategory::Pattern, copy);
        }
    }

    /// Whether the shading `name` stays, which the operator `index` paints. Reports one that shows
    /// a picture in an area.
    fn keeps_shading(&mut self, index: usize, name: &PdfName) -> bool {
        let Some(object) = self.painted.get(&index).copied() else {
            return false;
        };
        if self.is_removed(object) {
            return false;
        }
        let clip = object.clip.map(|clip| Quad::from(clip).corners);
        let mut areas = self.targets.areas.iter();
        let is_covered = areas.any(|area| clip.is_none_or(|clip| area.overlaps(&clip)));
        let reader = self.document.reader();
        let paint = PaintCheck {
            node: self.node,
            reader: &reader,
        };
        if is_covered && paint.is_picture(name) {
            let problem = RedactionProblem::IndivisiblePaint(self.node.object);
            self.findings.add_problem(problem);
        }
        true
    }

    /// Reports `object`, some of which stays, when it is painted with a picture.
    pub(crate) fn check_paint(&mut self, object: &PageObject) {
        let reader = self.document.reader();
        let paint = PaintCheck {
            node: self.node,
            reader: &reader,
        };
        if !self.targets.areas.is_empty() && paint.is_indivisible(object) {
            let problem = RedactionProblem::IndivisiblePaint(self.node.object);
            self.findings.add_problem(problem);
        }
    }
}
