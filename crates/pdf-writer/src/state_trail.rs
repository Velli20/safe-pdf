//! What sets up the graphics state at a place in existing content.

use std::{
    collections::{BTreeMap, BTreeSet},
    mem::{self, Discriminant},
};

use pdf_content_stream_operators::variants::PdfOperatorVariant as Operator;
use pdf_object_reader::pdf_name::PdfName;
use pdf_page_content::{PageContent, PageObjectKind};

use crate::content_patch::ContentPatch;

/// The operators that lead to the graphics state at a place in existing content, without what is
/// painted on the way. Repeating them where the state is that of a new page sets it up again.
///
/// Text positions are not part of it.
pub(crate) struct StateTrail {
    /// Those outside of all saved states, and then those of each state that is saved there.
    pub(crate) levels: Vec<TrailLevel>,
}

/// The changes to the graphics state since it was saved.
#[derive(Clone, Default)]
pub(crate) struct TrailLevel {
    /// The operator that saved it; `None` outside of all saved states.
    pub(crate) save: Option<usize>,
    /// Whether text restricts what is painted, which cannot be repeated without showing it.
    pub(crate) clips_to_text: bool,
    /// The changes that still have an effect, in order.
    settings: Vec<Setting>,
}

/// A change to the graphics state.
#[derive(Clone)]
struct Setting {
    /// What it changes.
    target: Target,
    /// How it is repeated.
    step: TrailStep,
}

/// How a change to the graphics state is repeated.
#[derive(Clone)]
enum TrailStep {
    /// By this operator of the existing content.
    Existing(usize),
    /// By a new operator.
    New(Operator),
}

/// What an operator changes. A later change to the same replaces an earlier one.
#[derive(Clone, PartialEq)]
enum Target {
    /// Something that depends on its earlier value: the user space or the clip.
    Accumulated,
    /// The parameters in this graphics state dictionary.
    Dictionary(PdfName),
    /// The color space for filling, and with it the color.
    FillSpace,
    /// The color for filling.
    FillColor,
    /// The color space for stroking, and with it the color.
    StrokeSpace,
    /// The color for stroking.
    StrokeColor,
    /// The one parameter that such an operator sets.
    Parameter(Discriminant<Operator>),
}

impl Target {
    /// What `operator` changes, if anything that lasts.
    fn of(operator: &Operator) -> Option<Self> {
        Some(match operator {
            Operator::ConcatMatrix { .. } => Self::Accumulated,
            Operator::SetGraphicsStateFromDict { dict_name } => Self::Dictionary(dict_name.clone()),
            Operator::SetGrayFill { .. }
            | Operator::SetRGBFill { .. }
            | Operator::SetCMYKFill { .. }
            | Operator::SetNonStrokingColorSpace { .. } => Self::FillSpace,
            Operator::SetNonStrokingColor(_) => Self::FillColor,
            Operator::SetGrayStroke { .. }
            | Operator::SetRGBStroke { .. }
            | Operator::SetCMYKStroke { .. }
            | Operator::SetStrokeColorSpace { .. } => Self::StrokeSpace,
            Operator::SetStrokingColor(_) => Self::StrokeColor,
            Operator::SetLineWidth { .. }
            | Operator::SetLineCapStyle { .. }
            | Operator::SetLineJoinStyle { .. }
            | Operator::SetMiterLimit { .. }
            | Operator::SetDashPattern { .. }
            | Operator::SetFlatnessTolerance { .. }
            | Operator::SetRenderingIntent { .. }
            | Operator::SetCharacterSpacing { .. }
            | Operator::SetWordSpacing { .. }
            | Operator::SetHorizontalScaling { .. }
            | Operator::SetLeading { .. }
            | Operator::SetFont { .. }
            | Operator::SetRenderingMode { .. }
            | Operator::SetTextRise { .. } => Self::Parameter(mem::discriminant(operator)),
            _ => return None,
        })
    }

    /// Whether nothing is left of `earlier` after this changes.
    fn replaces(&self, earlier: &Self) -> bool {
        match (self, earlier) {
            (Self::Accumulated, _) => false,
            (Self::FillSpace, Self::FillColor) | (Self::StrokeSpace, Self::StrokeColor) => true,
            _ => self == earlier,
        }
    }
}

impl TrailLevel {
    /// Whether the state is as it was when it was saved.
    pub(crate) fn is_unchanged(&self) -> bool {
        self.settings.is_empty() && !self.clips_to_text
    }

    /// Adds the change that `operator` makes, if it makes one that lasts.
    pub(crate) fn change(&mut self, operator: Operator) {
        if let Some(target) = Target::of(&operator) {
            self.add(Setting {
                target,
                step: TrailStep::New(operator),
            });
        }
    }

    /// Adds the change that the existing `operator` with this `index` makes, if it makes one that
    /// lasts.
    fn repeat_existing(&mut self, index: usize, operator: &Operator) {
        if let Some(target) = Target::of(operator) {
            self.add(Setting {
                target,
                step: TrailStep::Existing(index),
            });
        }
    }

    /// Adds the changes of `later`, made after these.
    pub(crate) fn append(&mut self, later: &Self) {
        self.clips_to_text |= later.clips_to_text;
        for setting in &later.settings {
            self.add(setting.clone());
        }
    }

    /// Makes the changes again.
    pub(crate) fn repeat(&self, patch: &mut ContentPatch<'_>) {
        for setting in &self.settings {
            match &setting.step {
                TrailStep::Existing(index) => patch.repeat_one(*index),
                TrailStep::New(operator) => patch.push(operator.clone()),
            }
        }
    }

    /// Adds a change and drops those it replaces.
    fn add(&mut self, setting: Setting) {
        self.settings
            .retain(|earlier| !setting.target.replaces(&earlier.target));
        self.settings.push(setting);
    }

    /// Adds the clip along a path, which the operators at `path` construct.
    fn clip(&mut self, path: &[usize]) {
        let construction = path.iter().map(|index| TrailStep::Existing(*index));
        let steps = construction.chain([TrailStep::New(Operator::EndPath)]);
        self.settings.extend(steps.map(|step| Setting {
            target: Target::Accumulated,
            step,
        }));
    }
}

impl StateTrail {
    /// Finds what sets up the state at each of `positions`, the numbers of operators of `content`
    /// before them.
    pub(crate) fn read(
        content: &PageContent,
        positions: &BTreeSet<usize>,
    ) -> BTreeMap<usize, Self> {
        let clipping_text = content.objects.iter().filter(|object| match &object.kind {
            PageObjectKind::Text(text) => text.rendering_mode.clips(),
            _ => false,
        });
        let mut clipping_text = clipping_text
            .map(|object| object.operators.start)
            .peekable();
        let mut operators = content.stream.operators.iter().enumerate();
        let mut reader = TrailReader::default();
        let mut visited = 0_usize;
        let mut trails = BTreeMap::new();
        for position in positions {
            let unvisited = position.saturating_sub(visited);
            for (index, operator) in operators.by_ref().take(unvisited) {
                reader.level.clips_to_text |= clipping_text.next_if_eq(&index).is_some();
                reader.visit(index, operator);
            }
            visited = *position;
            trails.insert(*position, reader.trail());
        }
        trails
    }

    /// Whether text restricts what is painted.
    pub(crate) fn clips_to_text(&self) -> bool {
        self.levels.iter().any(|level| level.clips_to_text)
    }

    /// The number of states that are saved.
    pub(crate) fn saves(&self) -> usize {
        self.levels.len().saturating_sub(1)
    }

    /// Whether the state outside of all saved ones is not that of a new page.
    pub(crate) fn is_exposed(&self) -> bool {
        self.levels
            .first()
            .is_some_and(|outermost| !outermost.is_unchanged())
    }
}

/// Follows the graphics state through content, operator by operator.
#[derive(Default)]
struct TrailReader {
    /// The levels outside of the current one.
    outer: Vec<TrailLevel>,
    /// The current level.
    level: TrailLevel,
    /// The operators that construct the current path.
    path: Vec<usize>,
    /// Whether that path will restrict the clip.
    path_clips: bool,
}

impl TrailReader {
    /// What sets up the current state.
    fn trail(&self) -> StateTrail {
        let mut levels = self.outer.clone();
        levels.push(self.level.clone());
        StateTrail { levels }
    }

    /// Handles the operator `index`.
    fn visit(&mut self, index: usize, operator: &Operator) {
        let is_clip = matches!(operator, Operator::ClipNonZero | Operator::ClipEvenOdd);
        if is_clip || operator.constructs_path() {
            self.path.push(index);
            self.path_clips |= is_clip;
        } else if operator.ends_path() {
            self.end_path();
        } else {
            self.change_state(index, operator);
        }
    }

    /// Ends the current path, which can restrict the clip.
    fn end_path(&mut self) {
        if mem::take(&mut self.path_clips) {
            self.level.clip(&self.path);
        }
        self.path.clear();
    }

    /// Handles the operator `index`, which is not part of a path.
    fn change_state(&mut self, index: usize, operator: &Operator) {
        match operator {
            Operator::SaveGraphicsState => {
                let saved = TrailLevel {
                    save: Some(index),
                    ..TrailLevel::default()
                };
                self.outer.push(mem::replace(&mut self.level, saved));
            }
            Operator::RestoreGraphicsState => {
                if let Some(outer) = self.outer.pop() {
                    self.level = outer;
                }
            }
            Operator::MoveTextPositionAndSetLeading { ty, .. } => {
                self.level.change(Operator::SetLeading { leading: -*ty });
            }
            Operator::SetSpacingMoveShowText {
                word_spacing,
                char_spacing,
                ..
            } => {
                self.level.change(Operator::SetWordSpacing {
                    spacing: *word_spacing,
                });
                self.level.change(Operator::SetCharacterSpacing {
                    spacing: *char_spacing,
                });
            }
            _ => self.level.repeat_existing(index, operator),
        }
    }
}
