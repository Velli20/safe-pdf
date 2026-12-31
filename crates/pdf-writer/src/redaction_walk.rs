//! The operators of a content stream without what is removed.

use std::{
    collections::{BTreeMap, BTreeSet},
    mem,
};

use bytes::Bytes;
use pdf_content_stream_operators::{
    PdfTextItem, color_operators::ColorOperands, variants::PdfOperatorVariant as Operator,
};
use pdf_graphics::{
    ConvexArea, PaintMode, pdf_path::PdfPath, quad::Quad, rect::Rect, transform::Transform,
};
use pdf_object_reader::{
    dictionary::Dictionary, inline_bytes::InlineBytes, object_variant::ObjectVariant,
    pdf_name::PdfName, stream::StreamObject,
};
use pdf_page_content::{PageObject, PageObjectId, PageObjectKind};

use crate::{
    edited_document::EditedDocument,
    error::WriteResult,
    redaction_content::RedactedPart,
    redaction_findings::RedactionFindings,
    redaction_images::{ImageOverwriter, areas_in_image},
    redaction_layout::{PlacedCodes, RedactedRows},
    redaction_paint::PaintCheck,
    redaction_paths::PaintedPath,
    redaction_patterns::PatternUses,
    redaction_removals::NodeRemovals,
    redaction_report::RedactionProblem,
    redaction_request::ContentTargets,
    redaction_sequences::{MarkedSequence, without_texts},
    redaction_spacing::TextSpacing,
    redaction_tree::{DrawnNode, PartKind},
    redaction_uses::ContentUse,
    resource_builder::{ResourceBuilder, ResourceCategory},
};

/// How much further than half their width lines can reach, at corners and ends.
const CORNER_REACH: f32 = 1.5;
/// The least that a line reaches, on the page, since no line is thinner than a pixel.
const LEAST_REACH: f32 = 0.25;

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
struct WalkState {
    /// Maps user space to page space.
    transform: Transform,
    /// The width of lines.
    line_width: f32,
    /// How text is spaced originally.
    spacing: TextSpacing,
    /// The spacing that the operators so far set.
    written_spacing: TextSpacing,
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
    /// The content.
    node: &'a DrawnNode,
    /// What is removed.
    targets: ContentTargets<'a>,
    /// The glyphs and objects among it.
    removals: &'a NodeRemovals,
    /// The new places of the text around it.
    rows: &'a RedactedRows,
    /// What became of the streams that it draws.
    parts: &'a BTreeMap<usize, RedactedPart>,
    /// The objects by the operator that paints them.
    painted: BTreeMap<usize, &'a PageObject>,
    /// The operators that begin a text object in which text is placed anew; `None` for text outside
    /// of any.
    placed_texts: BTreeSet<Option<usize>>,
    /// The operator that began the current text object.
    text: Option<usize>,
    /// The current state, and those to return to.
    states: Vec<WalkState>,
    /// The path under construction.
    path: PdfPath,
    /// The operators that constructed it.
    path_operators: Vec<Operator>,
    /// The operator that makes it the clip.
    clip: Option<Operator>,
    /// How many sequences of marked content are open.
    open_sequences: usize,
    /// The operators from which something was removed.
    touched: BTreeSet<usize>,
    /// The operators so far.
    output: Vec<Operator>,
    /// What they use.
    resources: ResourceBuilder,
    /// Whether something was replaced.
    is_changed: bool,
    /// Whether an area covered something but text.
    is_covered: bool,
}

impl<'a> ContentWalk<'a> {
    /// Starts at the first operator of `node`.
    pub(crate) fn new(
        node: &'a DrawnNode,
        targets: ContentTargets<'a>,
        removals: &'a NodeRemovals,
        rows: &'a RedactedRows,
        parts: &'a BTreeMap<usize, RedactedPart>,
    ) -> Self {
        let painted: BTreeMap<usize, &PageObject> = node
            .content
            .objects
            .iter()
            .map(|object| (object.operators.end.saturating_sub(1), object))
            .collect();
        let mut walk = Self {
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
    pub(crate) fn run(
        mut self,
        document: &mut EditedDocument,
        findings: &mut RedactionFindings,
    ) -> WriteResult<WalkedContent> {
        self.is_changed = !self.removals.is_empty();
        for (index, operator) in self.node.content.stream.operators.iter().enumerate() {
            if self.construct_path(operator)
                || self.end_path(index, operator, document, findings)
                || self.change_text(index, operator)
            {
                continue;
            }
            self.change_state(index, operator, document, findings)?;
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
    fn state(&self) -> WalkState {
        let transform = self.node.content.place.transform;
        let state = self.states.last().copied();
        state.unwrap_or_else(|| WalkState::new(transform))
    }

    /// Whether `object` is removed as a whole.
    fn is_removed(&self, object: &PageObject) -> bool {
        self.removals.objects.contains(&object.id)
    }

    /// Holds operators that construct a path back until it ends. Returns whether `operator` is
    /// one.
    fn construct_path(&mut self, operator: &Operator) -> bool {
        if matches!(operator, Operator::ClipNonZero | Operator::ClipEvenOdd) {
            self.clip = Some(operator.clone());
        } else if !operator.extend_path(&mut self.path) {
            return false;
        }
        self.path_operators.push(operator.clone());
        true
    }

    /// Copies the path that `operator` ends, without what is removed. Returns whether it ends one.
    fn end_path(
        &mut self,
        index: usize,
        operator: &Operator,
        document: &EditedDocument,
        findings: &mut RedactionFindings,
    ) -> bool {
        if !operator.ends_path() {
            return false;
        }
        let mut path = mem::take(&mut self.path);
        if closes_path(operator) {
            path.close();
        }
        let path_operators = mem::take(&mut self.path_operators);
        let state = self.state();
        let half = state.line_width * state.transform.max_scale() / 2.0;
        let mut painted = PaintedPath {
            path: &path,
            transform: state.transform,
            paint: paint_mode(operator),
            fills_even_odd: fills_even_odd(operator),
            clip: self.clip.take(),
            line_reach: (half * CORNER_REACH).max(LEAST_REACH),
        };
        let object = self.painted.get(&index).copied();
        let is_removed = object.is_some_and(|object| self.is_removed(object));
        if painted.paint.is_some() && (is_removed || self.decorates_row(&painted)) {
            self.is_changed = true;
            findings.report.paths = findings.report.paths.saturating_add(1);
            painted.paint = None;
            if painted.clip.is_none() {
                return true;
            }
            self.output.extend(path_operators);
            self.output.push(Operator::EndPath);
            return true;
        }
        let Some(cut) = painted.cut(self.targets.areas) else {
            self.output.extend(path_operators);
            self.output.push(operator.clone());
            return true;
        };
        let reader = document.reader();
        let paint = PaintCheck {
            node: self.node,
            reader: &reader,
        };
        let stays = cut.iter().any(|operator| paint_mode(operator).is_some());
        if stays && object.is_some_and(|object| paint.is_indivisible(object)) {
            findings.add_problem(RedactionProblem::IndivisiblePaint(self.node.object));
        }
        if let Some(object) = object.filter(|_| !stays) {
            findings.originals.extend(paint.pictures(object));
        }
        self.is_changed = true;
        self.is_covered = true;
        findings.report.paths = findings.report.paths.saturating_add(1);
        self.output.extend(cut);
        true
    }

    /// Whether `painted` is an underline or background of a row from which text is removed, whose
    /// length tells that of the text.
    fn decorates_row(&self, painted: &PaintedPath<'_>) -> bool {
        if self.rows.extents.is_empty() {
            return false;
        }
        let points: Vec<_> = painted
            .path
            .flattened(&painted.transform)
            .into_iter()
            .flat_map(|subpath| subpath.points)
            .collect();
        let mut rows = self.rows.extents.iter();
        !points.is_empty() && rows.any(|row| row.contains_all(&points))
    }

    /// Copies operators that show or position text. Returns whether `operator` is one.
    fn change_text(&mut self, index: usize, operator: &Operator) -> bool {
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

    /// Copies the other operators, with new names for what was replaced.
    fn change_state(
        &mut self,
        index: usize,
        operator: &Operator,
        document: &mut EditedDocument,
        findings: &mut RedactionFindings,
    ) -> WriteResult<()> {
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
                self.select_state(index, dict_name, document)?;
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
                    *begin = without_texts(begin, &self.node.resources, &document.reader());
                }
            }
            Operator::EndMarkedContent => {
                if self.open_sequences == 0 {
                    return Ok(());
                }
                self.open_sequences = self.open_sequences.saturating_sub(1);
            }
            Operator::InvokeXObject { name } => {
                if !self.draw_external(index, name, document, findings)? {
                    return Ok(());
                }
            }
            Operator::InlineImage(_) => {
                if self.removes_inline_image(index) {
                    self.is_changed = true;
                    let removed = &mut findings.report.removed_images;
                    *removed = removed.saturating_add(1);
                    return Ok(());
                }
            }
            Operator::PaintShading { name } => {
                if !self.keeps_shading(index, name, document, findings) {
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
    fn select_state(
        &mut self,
        index: usize,
        name: &mut PdfName,
        document: &EditedDocument,
    ) -> WriteResult<()> {
        let named = self
            .node
            .resources
            .get(ResourceCategory::GraphicsState, name);
        let Some(named) = named else {
            return Ok(());
        };
        let reader = document.reader();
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

    /// Draws what is left of the image or form `name`. Returns whether anything is.
    fn draw_external(
        &mut self,
        index: usize,
        name: &mut PdfName,
        document: &mut EditedDocument,
        findings: &mut RedactionFindings,
    ) -> WriteResult<bool> {
        let Some(object) = self.painted.get(&index).copied() else {
            // It is not known what it draws, if anything.
            return Ok(false);
        };
        if self.is_removed(object) {
            return Ok(false);
        }
        if let Some(part) = self
            .parts
            .get(&index)
            .filter(|part| part.kind == PartKind::Form)
        {
            if part.has_removals {
                self.check_paint(object, document, findings);
            }
            if let Some(copy) = part.copy {
                let copy = ObjectVariant::Reference(copy);
                *name = self.resources.add(ResourceCategory::XObject, copy);
            }
            return Ok(true);
        }
        if !matches!(object.kind, PageObjectKind::Image) {
            return Ok(true);
        }
        let covering = self.covering_image(object);
        if covering.is_empty() {
            return Ok(true);
        }
        self.is_changed = true;
        self.is_covered = true;
        self.touched.insert(index);
        let image = self.node.resources.get(ResourceCategory::XObject, name);
        let Some(ObjectVariant::Reference(image)) = image else {
            return Ok(false);
        };
        let image = *image;
        let corners = unit_square(object).corners;
        let mut areas = self.targets.areas.iter();
        let covered = areas.any(|area| area.contains_all(&corners));
        let in_image = areas_in_image(&covering, &object.transform);
        let (Some(in_image), false) = (in_image, covered) else {
            let stream: StreamObject = document.reader().read_indirect(image)?;
            findings.uses.add(ContentUse {
                object: image,
                data: vec![stream.data.clone()],
                output: Bytes::new(),
                is_covered: true,
            });
            findings.originals.push(stream.data);
            let removed = &mut findings.report.removed_images;
            *removed = removed.saturating_add(1);
            return Ok(false);
        };
        self.check_paint(object, document, findings);
        let mut overwriter = ImageOverwriter {
            document,
            areas: in_image,
            findings,
        };
        Ok(match overwriter.overwrite(image) {
            Ok(copy) => {
                let copy = ObjectVariant::Reference(copy);
                *name = self.resources.add(ResourceCategory::XObject, copy);
                let overwritten = &mut findings.report.overwritten_images;
                *overwritten = overwritten.saturating_add(1);
                true
            }
            Err(reason) => {
                findings.add_problem(RedactionProblem::Image {
                    object: self.node.object,
                    reason,
                });
                false
            }
        })
    }

    /// The areas that cover some of the image `object`.
    fn covering_image(&self, object: &PageObject) -> Vec<ConvexArea> {
        let corners = unit_square(object).corners;
        let areas = self.targets.areas.iter().chain(self.targets.image_areas);
        areas
            .filter(|area| area.overlaps(&corners))
            .cloned()
            .collect()
    }

    /// Whether the inline image that the operator `index` draws is removed. Its data is part of the
    /// content, so no part of it stays when some is covered.
    fn removes_inline_image(&mut self, index: usize) -> bool {
        let Some(object) = self.painted.get(&index).copied() else {
            return false;
        };
        let is_removed = self.is_removed(object) || !self.covering_image(object).is_empty();
        if is_removed {
            self.touched.insert(index);
            self.is_covered = true;
        }
        is_removed
    }

    /// Whether the shading `name` stays, which the operator `index` paints. Reports one that shows
    /// a picture in an area.
    fn keeps_shading(
        &self,
        index: usize,
        name: &PdfName,
        document: &EditedDocument,
        findings: &mut RedactionFindings,
    ) -> bool {
        let Some(object) = self.painted.get(&index) else {
            return false;
        };
        if self.is_removed(object) {
            return false;
        }
        let clip = object.clip.map(|clip| Quad::from(clip).corners);
        let mut areas = self.targets.areas.iter();
        let is_covered = areas.any(|area| clip.is_none_or(|clip| area.overlaps(&clip)));
        let reader = document.reader();
        let paint = PaintCheck {
            node: self.node,
            reader: &reader,
        };
        if is_covered && paint.is_picture(name) {
            findings.add_problem(RedactionProblem::IndivisiblePaint(self.node.object));
        }
        true
    }

    /// Reports `object`, some of which stays, when it is painted with a picture.
    fn check_paint(
        &self,
        object: &PageObject,
        document: &EditedDocument,
        findings: &mut RedactionFindings,
    ) {
        let reader = document.reader();
        let paint = PaintCheck {
            node: self.node,
            reader: &reader,
        };
        if !self.targets.areas.is_empty() && paint.is_indivisible(object) {
            findings.add_problem(RedactionProblem::IndivisiblePaint(self.node.object));
        }
    }
}

/// Where the image `object` is on the page.
fn unit_square(object: &PageObject) -> Quad {
    Quad::from(Rect::UNIT_RECT).transformed(&object.transform)
}

/// How an operator that ends a path paints it.
fn paint_mode(operator: &Operator) -> Option<PaintMode> {
    match operator {
        Operator::StrokePath | Operator::CloseStrokePath => Some(PaintMode::Stroke),
        Operator::FillPathNonZero | Operator::FillPathEvenOdd => Some(PaintMode::Fill),
        Operator::FillAndStrokePathNonZero
        | Operator::FillAndStrokePathEvenOdd
        | Operator::CloseFillAndStrokePathNonZero
        | Operator::CloseFillAndStrokePathEvenOdd => Some(PaintMode::FillAndStroke),
        _ => None,
    }
}

/// Whether an operator fills by the even-odd rule.
fn fills_even_odd(operator: &Operator) -> bool {
    matches!(
        operator,
        Operator::FillPathEvenOdd
            | Operator::FillAndStrokePathEvenOdd
            | Operator::CloseFillAndStrokePathEvenOdd
    )
}

/// Whether an operator closes the path before it paints it.
fn closes_path(operator: &Operator) -> bool {
    matches!(
        operator,
        Operator::CloseStrokePath
            | Operator::CloseFillAndStrokePathNonZero
            | Operator::CloseFillAndStrokePathEvenOdd
    )
}
