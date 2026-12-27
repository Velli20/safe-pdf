//! Interpretation of content streams without drawing them.

use std::{collections::HashMap, mem, ops::Range, sync::Arc};

use pdf_content_stream_operators::{
    PdfTextItem,
    marked_content_operators::{BeginMarkedContentWithProps, MarkedContentProperties},
    variants::PdfOperatorVariant as Operator,
};
use pdf_font::{PdfFontSpec, pdf_font_handle::PdfFontHandle};
use pdf_graphics::{pdf_path::PdfPath, rect::Rect, transform::Transform};
use pdf_object_reader::pdf_name::PdfName;
use pdf_resources::{
    external_graphics_state::ExternalGraphicsState, font_selection::FontSelection,
    resource::Resource, resources::Resources,
};
use pdf_text_engine::{FontSystem, TextError, text::PdfTextRun};

use crate::{
    graphics_state::{ClipBounds, GraphicsState},
    page_object::{ObjectScope, PageObject, PageObjectId, PageObjectKind, PathObject},
    text_object::{TextFont, TextGlyph, TextObject},
};

/// Finds the objects a content stream paints.
pub(crate) struct ContentInterpreter<'a> {
    /// What names in the content refer to.
    resources: &'a Resources,
    /// Loads fonts and lays out text.
    fonts: &'a FontSystem,
    /// The fonts loaded so far.
    loaded_fonts: HashMap<PdfName, Option<Arc<PdfFontHandle>>>,
    /// The current graphics state.
    state: GraphicsState,
    /// The states saved by `q`.
    groups: Vec<Group>,
    /// The marked content around the current operator.
    marked_content: Vec<MarkedContent>,
    /// Whether the current operator is in a text object.
    is_in_text: bool,
    /// The path under construction.
    path: PathInProgress,
    /// The objects found so far.
    objects: Vec<PageObject>,
}

/// Content between `q` and `Q`.
struct Group {
    /// The state to restore.
    state: GraphicsState,
    /// The operator that saved it, unless it did so within a text object.
    save: Option<usize>,
    /// The number of objects before the group.
    first_object: usize,
}

/// Marked content that has begun.
struct MarkedContent {
    /// The operator that began it, if its inline properties state a text for it.
    actual_text: Option<usize>,
}

/// A path that has not been painted yet.
#[derive(Default)]
struct PathInProgress {
    /// The segments in user space.
    path: PdfPath,
    /// The first operator that constructs it.
    start: Option<usize>,
    /// Whether it will restrict the clip.
    clips: bool,
}

/// What a path-painting operator does.
#[derive(Clone, Copy, Default)]
struct PathPainting {
    /// Fills the interior.
    fills: bool,
    /// Strokes the outline.
    strokes: bool,
}

impl PathPainting {
    /// Only fills.
    const FILL: Self = Self {
        fills: true,
        strokes: false,
    };
    /// Only strokes.
    const STROKE: Self = Self {
        fills: false,
        strokes: true,
    };
    /// Fills and strokes.
    const BOTH: Self = Self {
        fills: true,
        strokes: true,
    };
}

impl<'a> ContentInterpreter<'a> {
    /// Starts in the state a page starts in.
    pub(crate) fn new(resources: &'a Resources, fonts: &'a FontSystem) -> Self {
        Self {
            resources,
            fonts,
            loaded_fonts: HashMap::new(),
            state: GraphicsState::default(),
            groups: Vec::new(),
            marked_content: Vec::new(),
            is_in_text: false,
            path: PathInProgress::default(),
            objects: Vec::new(),
        }
    }

    /// The objects that `operators` paint, in drawing order.
    pub(crate) fn interpret(mut self, operators: &[Operator]) -> Vec<PageObject> {
        for (index, operator) in operators.iter().enumerate() {
            if self.construct_path(index, operator) || self.paint_path(index, operator) {
                continue;
            }
            self.change_text_state(index, operator);
            self.change_state(index, operator);
            if let Some(items) = operator.shown_text() {
                self.show_text(index, items);
            }
        }
        self.objects
    }

    /// Handles operators that construct a path. Returns whether `operator` is one.
    fn construct_path(&mut self, index: usize, operator: &Operator) -> bool {
        let path = &mut self.path.path;
        match *operator {
            Operator::MoveTo { x, y } => path.move_to(x, y),
            Operator::LineTo { x, y } => path.line_to(x, y),
            Operator::CurveTo {
                x1,
                y1,
                x2,
                y2,
                x3,
                y3,
            } => path.curve_to(x1, y1, x2, y2, x3, y3),
            Operator::CurveToV { x2, y2, x3, y3 } => {
                let (x1, y1) = path.current_point().unwrap_or((x2, y2));
                path.curve_to(x1, y1, x2, y2, x3, y3);
            }
            Operator::CurveToY { x1, y1, x3, y3 } => path.curve_to(x1, y1, x3, y3, x3, y3),
            Operator::Rectangle {
                x,
                y,
                width,
                height,
            } => path.rect(x, y, width, height),
            Operator::ClosePath => path.close(),
            Operator::ClipNonZero | Operator::ClipEvenOdd => self.path.clips = true,
            _ => return false,
        }
        self.path.start.get_or_insert(index);
        true
    }

    /// Handles operators that end a path. Returns whether `operator` is one.
    fn paint_path(&mut self, index: usize, operator: &Operator) -> bool {
        let painting = match operator {
            Operator::EndPath => PathPainting::default(),
            Operator::StrokePath | Operator::CloseStrokePath => PathPainting::STROKE,
            Operator::FillPathNonZero | Operator::FillPathEvenOdd => PathPainting::FILL,
            Operator::FillAndStrokePathNonZero
            | Operator::FillAndStrokePathEvenOdd
            | Operator::CloseFillAndStrokePathNonZero
            | Operator::CloseFillAndStrokePathEvenOdd => PathPainting::BOTH,
            _ => return false,
        };
        let PathInProgress { path, start, clips } = mem::take(&mut self.path);
        let bounds = path.bounds(&self.state.transform).ok().flatten();
        if let (Some(start), true) = (start, painting.fills || painting.strokes) {
            let kind = PageObjectKind::Path(PathObject {
                is_filled: painting.fills,
                is_stroked: painting.strokes,
                clips,
            });
            let painted = bounds.map(|bounds| bounds.inset(-self.line_reach(painting)));
            self.add_object(kind, start..index.saturating_add(1), painted);
        }
        if clips {
            self.state.clip_to(bounds);
        }
        true
    }

    /// How far what is painted reaches beyond the points of a path, at least the hairline that
    /// even a path without an interior is drawn as.
    fn line_reach(&self, painting: PathPainting) -> f32 {
        const HAIRLINE_REACH: f32 = 0.25;
        if !painting.strokes {
            return HAIRLINE_REACH;
        }
        let reach = self.state.line_width * self.state.transform.max_scale() / 2.0;
        reach.max(HAIRLINE_REACH)
    }

    /// Handles operators that position text or change how it is shown.
    fn change_text_state(&mut self, index: usize, operator: &Operator) {
        let state = &mut self.state;
        match operator {
            Operator::BeginText => {
                self.is_in_text = true;
                state.position.set_matrices(Transform::identity());
            }
            Operator::EndText => self.is_in_text = false,
            Operator::MoveTextPosition { tx, ty } => state.position.move_line_position(*tx, *ty),
            Operator::MoveTextPositionAndSetLeading { tx, ty } => {
                state.position.leading = -*ty;
                state.position.move_line_position(*tx, *ty);
            }
            Operator::SetTextMatrix { matrix } => state.position.set_matrices(*matrix),
            Operator::MoveToNextLine | Operator::MoveNextLineShowText { .. } => {
                state.position.move_to_next_line();
            }
            Operator::SetSpacingMoveShowText {
                word_spacing,
                char_spacing,
                ..
            } => {
                state.style.word_spacing = *word_spacing;
                state.style.character_spacing = *char_spacing;
                state.position.move_to_next_line();
            }
            Operator::SetCharacterSpacing { spacing } => state.style.character_spacing = *spacing,
            Operator::SetWordSpacing { spacing } => state.style.word_spacing = *spacing,
            Operator::SetHorizontalScaling { scale } => {
                state.style.horizontal_scale = *scale / 100.0;
            }
            Operator::SetLeading { leading } => state.position.leading = *leading,
            Operator::SetTextRise { rise } => state.style.rise = *rise,
            Operator::SetRenderingMode { mode } => state.rendering_mode = *mode,
            Operator::SetFont { name, size } => self.select_font(index, name, *size),
            _ => {}
        }
    }

    /// Handles the other operators that change the graphics state, and those that paint
    /// something other than paths and text.
    fn change_state(&mut self, index: usize, operator: &Operator) {
        let after = index.saturating_add(1);
        match operator {
            Operator::SaveGraphicsState => self.groups.push(Group {
                state: self.state.clone(),
                save: (!self.is_in_text).then_some(index),
                first_object: self.objects.len(),
            }),
            Operator::RestoreGraphicsState => self.end_group(),
            Operator::ConcatMatrix { matrix } => {
                self.state.transform.post_concat(matrix);
            }
            Operator::SetLineWidth { width } => self.state.line_width = *width,
            Operator::SetGraphicsStateFromDict { dict_name } => {
                if let Some(state) = self.resources.external_graphics_state(dict_name) {
                    self.apply_external_state(index, &state);
                }
            }
            Operator::SetGrayFill { .. }
            | Operator::SetRGBFill { .. }
            | Operator::SetCMYKFill { .. }
            | Operator::SetNonStrokingColorSpace { .. } => self.state.fill.select_space(index),
            Operator::SetGrayStroke { .. }
            | Operator::SetRGBStroke { .. }
            | Operator::SetCMYKStroke { .. }
            | Operator::SetStrokeColorSpace { .. } => self.state.stroke.select_space(index),
            Operator::SetNonStrokingColor(_) => self.state.fill.color = Some(index),
            Operator::SetStrokingColor(_) => self.state.stroke.color = Some(index),
            Operator::BeginMarkedContent { .. } => {
                self.marked_content
                    .push(MarkedContent { actual_text: None });
            }
            Operator::BeginMarkedContentWithProps(begin) => {
                let actual_text = states_text(begin).then_some(index);
                self.marked_content.push(MarkedContent { actual_text });
            }
            Operator::EndMarkedContent => {
                self.marked_content.pop();
            }
            Operator::InvokeXObject { name } => self.paint_external_object(index, name),
            Operator::InlineImage(_) => {
                self.add_object(PageObjectKind::Image, index..after, self.image_bounds());
            }
            Operator::PaintShading { name } if self.resources.shading(name).is_some() => {
                // It fills the clip, whatever that is.
                let everything = match self.state.clip {
                    Some(ClipBounds::Inside(clip)) => Some(clip),
                    _ => None,
                };
                self.add_object(PageObjectKind::Shading, index..after, everything);
            }
            _ => {}
        }
    }

    /// Restores the state saved last.
    fn end_group(&mut self) {
        let Some(group) = self.groups.pop() else {
            return;
        };
        if let Some(save) = group.save
            && let Some([object]) = self.objects.get_mut(group.first_object..)
        {
            object.scope = Some(ObjectScope {
                save,
                transform: group.state.transform,
            });
        }
        self.state = group.state;
    }

    /// Applies the entries of a graphics state dictionary that are kept track of.
    fn apply_external_state(&mut self, index: usize, state: &ExternalGraphicsState) {
        if let Some(width) = state.line_width {
            self.state.line_width = width;
        }
        let Some(font) = &state.font else {
            return;
        };
        let resource = font.font.get().ok();
        let handle = match resource.as_deref() {
            Some(Resource::Font { font, .. }) => self.load_font(Arc::clone(font)),
            _ => None,
        };
        self.state.font = handle;
        self.state.font_operator = Some(index);
        self.state.style.font_size = font.size;
    }

    /// Selects the font resource `name`, as the operator `index` does.
    fn select_font(&mut self, index: usize, name: &PdfName, size: f32) {
        let font = match self.loaded_fonts.get(name) {
            Some(font) => font.clone(),
            None => {
                let selection = FontSelection::new(name, Some(self.resources), None);
                let font = self.load_font(selection.spec());
                self.loaded_fonts.insert(name.clone(), font.clone());
                font
            }
        };
        self.state.font = font;
        self.state.font_operator = Some(index);
        self.state.style.font_size = size;
    }

    /// Loads the font `spec` describes, unless it is unusable.
    fn load_font(&self, spec: Arc<PdfFontSpec>) -> Option<Arc<PdfFontHandle>> {
        self.fonts.load_pdf_font(spec).ok().map(Arc::new)
    }

    /// Adds the text that the operator `index` shows and moves past it.
    fn show_text(&mut self, index: usize, items: &[PdfTextItem]) {
        let start = self.state.position;
        let font = self.state.font.clone();
        let glyphs = match &font {
            Some(font) => self.lay_out(font, items),
            None => Vec::new(),
        };
        let shows_text = items
            .iter()
            .any(|item| matches!(item, PdfTextItem::Text(codes) if !codes.is_empty()));
        if !shows_text {
            // It only moves the position.
            return;
        }
        let bounds = glyphs
            .iter()
            .map(|glyph| glyph.bounds)
            .reduce(|line, glyph| line.union(&glyph));
        let font = font
            .zip(self.state.font_operator)
            .map(|(handle, operator)| TextFont { handle, operator });
        let text = TextObject {
            start,
            end: self.state.position,
            style: self.state.style,
            rendering_mode: self.state.rendering_mode,
            font,
            glyphs,
            actual_text: self
                .marked_content
                .iter()
                .rev()
                .find_map(|content| content.actual_text),
        };
        let kind = PageObjectKind::Text(Box::new(text));
        self.add_object(kind, index..index.saturating_add(1), bounds);
    }

    /// Positions the glyphs of `items` and moves past them. Text that cannot be laid out has no
    /// glyphs and leaves the position where it is, as when it is drawn.
    fn lay_out(&mut self, font: &PdfFontHandle, items: &[PdfTextItem]) -> Vec<TextGlyph> {
        let mut text_to_page = self.state.position.matrix;
        text_to_page.concat(&self.state.transform);
        let mut glyphs = Vec::new();
        let mut codes = CodeCursor::new(items);
        let run = PdfTextRun {
            font,
            items,
            style: self.state.style,
        };
        let advance = self.fonts.visit_pdf(&run, |_, glyph| {
            if let Some(code) = codes.advance(usize::from(glyph.code.byte_len())) {
                glyphs.push(TextGlyph {
                    unicode: glyph.unicode,
                    item: code.item,
                    bytes: code.bytes,
                    offset: glyph.pen,
                    advance: glyph.advance,
                    bounds: text_to_page.map_rect(&glyph.bounds).normalized(),
                });
            }
            Ok::<(), TextError>(())
        });
        match advance {
            Ok(advance) => {
                self.state.position.advance(advance);
                glyphs
            }
            Err(_) => Vec::new(),
        }
    }

    /// Adds the image or form that the operator `index` paints.
    fn paint_external_object(&mut self, index: usize, name: &PdfName) {
        let Some(resource) = self.resources.xobject(name) else {
            return;
        };
        let operators = index..index.saturating_add(1);
        match resource.as_ref() {
            Resource::Image(_) | Resource::UnavailableImage => {
                self.add_object(PageObjectKind::Image, operators, self.image_bounds());
            }
            Resource::Form(form) => {
                let bounds = form.get().ok().and_then(|form| form.bounds());
                let bounds = bounds.map(|bounds| self.state.transform.map_rect(&bounds));
                self.add_object(PageObjectKind::Form, operators, bounds);
            }
            _ => {}
        }
    }

    /// The extent of an image painted now.
    fn image_bounds(&self) -> Option<Rect> {
        Some(self.state.transform.map_rect(&Rect::UNIT_RECT))
    }

    /// Adds an object that `operators` paint within `bounds`.
    fn add_object(&mut self, kind: PageObjectKind, operators: Range<usize>, bounds: Option<Rect>) {
        self.objects.push(PageObject {
            id: PageObjectId(self.objects.len()),
            kind,
            operators,
            bounds: bounds.and_then(|bounds| self.state.visible(bounds)),
            transform: self.state.transform,
            scope: None,
            fill: self.state.fill,
            stroke: self.state.stroke,
        });
    }
}

/// Whether the inline properties of marked content state a text for it.
fn states_text(begin: &BeginMarkedContentWithProps) -> bool {
    match begin.property_list() {
        Some(MarkedContentProperties::Inline(properties)) => {
            properties.get(b"ActualText").is_some()
        }
        _ => false,
    }
}

/// The place of a character code among shown strings.
struct CodePosition {
    /// The index of the string.
    item: usize,
    /// The bytes of the code in it.
    bytes: Range<usize>,
}

/// Follows the codes of shown strings as they are decoded.
struct CodeCursor<'a> {
    /// The strings and adjustments.
    items: &'a [PdfTextItem],
    /// The index of the current one.
    item: usize,
    /// The bytes decoded of it.
    decoded: usize,
}

impl<'a> CodeCursor<'a> {
    /// Starts at the first code.
    fn new(items: &'a [PdfTextItem]) -> Self {
        Self {
            items,
            item: 0,
            decoded: 0,
        }
    }

    /// Moves past the next code, which has `length` bytes, and returns its place.
    fn advance(&mut self, length: usize) -> Option<CodePosition> {
        loop {
            if let PdfTextItem::Text(codes) = self.items.get(self.item)?
                && self.decoded < codes.len()
            {
                let start = self.decoded;
                self.decoded = start.saturating_add(length).min(codes.len());
                return Some(CodePosition {
                    item: self.item,
                    bytes: start..self.decoded,
                });
            }
            self.item = self.item.saturating_add(1);
            self.decoded = 0;
        }
    }
}
