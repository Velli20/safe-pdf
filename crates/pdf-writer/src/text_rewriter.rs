//! New operators for text that was changed.

use std::mem;

use pdf_content_stream_operators::{PdfTextItem, variants::PdfOperatorVariant};
use pdf_font_embedding::{Direction, EmbeddedFont};
use pdf_graphics::{PaintTarget, point::Point, transform::Transform};
use pdf_object_reader::{
    inline_bytes::InlineBytes, object_variant::ObjectVariant, pdf_name::PdfName,
};
use pdf_object_writer::ObjectRef;
use pdf_page_content::{PageObject, TextFont, TextObject};
use pdf_text_engine::{FontSystem, text_parameters::TextParameters};

use crate::{
    color::ColorSpec,
    content_patch::ContentPatch,
    document_assets::DocumentAssets,
    error::{WriteError, WriteResult},
    object_edit::{CodeBoundary, CutEnd, ObjectEdit, TextEdit},
    placed_text::{ObjectLayout, PlacedContent, PlacedText, TextColorTarget},
    replacement_fonts::{PreparedContent, ReplacementFonts},
    resource_builder::{ResourceBuilder, ResourceCategory},
    text_operators::TextOperators,
};

/// How far the baseline of text on one line can seem to shift by rounding, in fractions of the font
/// size.
const LARGEST_SHIFT: f32 = 0.001;

/// What new content uses.
pub(crate) struct RewriteContext<'a> {
    /// The objects and embedded fonts of the document.
    pub(crate) assets: &'a mut DocumentAssets,
    /// The resources of the page.
    pub(crate) resources: &'a mut ResourceBuilder,
    /// Loads fonts and tells what they can draw.
    pub(crate) fonts: &'a FontSystem,
}

impl<'a> RewriteContext<'a> {
    /// The fonts for new text that looks like `text`, which `operators` show, at the size
    /// `font_size`. `fallback` draws what its font cannot.
    ///
    /// # Errors
    /// Fails when the text has no font.
    pub(crate) fn replacement_fonts<'t>(
        &self,
        operators: &[PdfOperatorVariant],
        text: &'t TextObject,
        font_size: f32,
        fallback: Option<ObjectRef<EmbeddedFont>>,
    ) -> WriteResult<ReplacementFonts<'t>>
    where
        'a: 't,
    {
        let own = text.font.as_ref().ok_or(WriteError::UnknownText)?;
        let embedded = self.embedded_font(operators, own);
        let parameters = TextParameters {
            font_size,
            ..text.parameters
        };
        let embedded = embedded.into_iter().chain(fallback);
        Ok(ReplacementFonts::new(
            self.fonts,
            &own.handle,
            embedded,
            parameters,
        ))
    }

    /// The font that was selected as `font`, if it was embedded while editing. Unlike the font as
    /// it is read from the page, it still has the glyphs that are not used yet.
    fn embedded_font(
        &self,
        operators: &[PdfOperatorVariant],
        font: &TextFont,
    ) -> Option<ObjectRef<EmbeddedFont>> {
        let PdfOperatorVariant::SetFont { name, .. } = operators.get(font.operator)? else {
            return None;
        };
        let resource = self.resources.get(ResourceCategory::Font, name)?;
        let ObjectVariant::Reference(id) = resource else {
            return None;
        };
        let font = ObjectRef::from_id(*id);
        self.assets.fonts.get(font).is_ok().then_some(font)
    }
}

/// Writes the operators that show one text object with its changes.
pub(crate) struct TextRewriter<'a, 'patch, 'context> {
    /// Receives the operators.
    patch: &'patch mut ContentPatch<'a>,
    /// What they use.
    context: &'patch mut RewriteContext<'context>,
    /// The object.
    object: &'patch PageObject,
    /// Its text.
    text: &'patch TextObject,
    /// The changes.
    edit: &'patch ObjectEdit,
    /// The strings and adjustments not written yet.
    items: Vec<PdfTextItem>,
    /// Whether the font of the text is selected, instead of one for new text.
    is_own_font: bool,
    /// The color that was selected for a part of the text.
    part_color: Option<ColorSpec>,
}

impl<'a, 'patch, 'context> TextRewriter<'a, 'patch, 'context> {
    /// Prepares to apply `edit` to `object`, which shows `text`.
    pub(crate) fn new(
        patch: &'patch mut ContentPatch<'a>,
        context: &'patch mut RewriteContext<'context>,
        object: &'patch PageObject,
        text: &'patch TextObject,
        edit: &'patch ObjectEdit,
    ) -> Self {
        Self {
            patch,
            context,
            object,
            text,
            edit,
            items: Vec::new(),
            is_own_font: true,
            part_color: None,
        }
    }

    /// Writes the operators. What follows is shown in the state it was shown in before.
    ///
    /// # Errors
    /// Fails when no font can draw the new text or an operand cannot be written.
    pub(crate) fn rewrite(mut self) -> WriteResult<()> {
        let Some(operator) = self.patch.existing(self.object.operators.start) else {
            return Ok(());
        };
        self.start_line(operator);
        let own_transform = self.own_transform()?;
        if let Some(transform) = own_transform {
            let matrix = transform.post_concatenated(&self.text.start.matrix);
            self.patch
                .push(PdfOperatorVariant::SetTextMatrix { matrix });
        }
        self.show_changed(operator, own_transform)?;
        if own_transform.is_some() || self.edit.layout.is_some() {
            self.return_to_end()?;
        }
        Ok(())
    }

    /// Writes operators that only move past the text. What follows is shown where it was before.
    pub(crate) fn remove(mut self) {
        let Some(operator) = self.patch.existing(self.object.operators.start) else {
            return;
        };
        self.start_line(operator);
        self.push_adjustment(self.shown_distance(), self.text.parameters.font_size);
        self.flush();
    }

    /// Writes a text object that shows the text, for a place where the graphics state is the same.
    ///
    /// # Errors
    /// Fails when no font can draw the new text or an operand cannot be written.
    pub(crate) fn draw_apart(mut self) -> WriteResult<()> {
        let Some(operator) = self.patch.existing(self.object.operators.start) else {
            return Ok(());
        };
        let start = self.text.start.matrix;
        let own_transform = self.own_transform()?;
        let matrix = match own_transform {
            Some(transform) => transform.post_concatenated(&start),
            None => start,
        };
        self.patch.push(PdfOperatorVariant::BeginText);
        self.set_spacing(operator);
        self.patch
            .push(PdfOperatorVariant::SetTextMatrix { matrix });
        self.show_changed(operator, own_transform)?;
        self.patch.push(PdfOperatorVariant::EndText);
        Ok(())
    }

    /// The matrix that moves the text itself. A transform of its whole scope moves it along with
    /// its clip instead.
    fn own_transform(&self) -> WriteResult<Option<Transform>> {
        match self.object.scope {
            Some(_) => Ok(None),
            None => self.edit.transform_within(&self.object.transform),
        }
    }

    /// Shows what `operator` does in the new look, and returns to the old one. `own_transform`
    /// moves the text itself.
    fn show_changed(
        &mut self,
        operator: &PdfOperatorVariant,
        own_transform: Option<Transform>,
    ) -> WriteResult<()> {
        let style = &self.edit.style;
        self.patch.select_colors(style, self.context.resources);
        if style.font_size.is_some() {
            self.select_own_font()?;
        }

        let items = operator.shown_text().unwrap_or_default();
        match &self.edit.layout {
            Some(layout) => self.show_layout(layout, items, own_transform)?,
            None => self.show(items)?,
        }

        if style.fill.is_some() {
            self.patch
                .restore_color(self.object.fill, PaintTarget::Fill);
        }
        if style.stroke.is_some() {
            self.patch
                .restore_color(self.object.stroke, PaintTarget::Stroke);
        }
        if let (Some(_), Some(font)) = (style.font_size, &self.text.font) {
            self.patch.repeat_one(font.operator);
        }
        Ok(())
    }

    /// Writes what `operator` does before it shows text.
    fn start_line(&mut self, operator: &PdfOperatorVariant) {
        self.set_spacing(operator);
        if matches!(
            operator,
            PdfOperatorVariant::MoveNextLineShowText { .. }
                | PdfOperatorVariant::SetSpacingMoveShowText { .. }
        ) {
            self.patch.push(PdfOperatorVariant::MoveToNextLine);
        }
    }

    /// Sets the spacing that `operator` sets before it shows text, if it does.
    fn set_spacing(&mut self, operator: &PdfOperatorVariant) {
        if let PdfOperatorVariant::SetSpacingMoveShowText {
            word_spacing,
            char_spacing,
            ..
        } = operator
        {
            self.patch.push(PdfOperatorVariant::SetWordSpacing {
                spacing: *word_spacing,
            });
            self.patch.push(PdfOperatorVariant::SetCharacterSpacing {
                spacing: *char_spacing,
            });
        }
    }

    /// Shows `items` with the changes to them.
    fn show(&mut self, items: &[PdfTextItem]) -> WriteResult<()> {
        let mut position = CodeBoundary::START;
        for edit in &self.edit.text {
            let cut = edit.cut(self.text).ok_or(WriteError::UnknownText)?;
            self.keep(items, position, cut.start.boundary);
            self.show_replacement(edit)?;
            if edit.holds_position && edit.replacement.is_empty() {
                self.move_by(Point::new(
                    cut.end.offset.x - cut.start.offset.x,
                    cut.end.offset.y - cut.start.offset.y,
                ));
            }
            position = cut.end.boundary;
        }
        self.keep(items, position, CodeBoundary::END);
        self.flush();
        Ok(())
    }

    /// Shows the parts of `layout`, whose glyphs are in `items`. `own_transform` moves them.
    fn show_layout(
        &mut self,
        layout: &ObjectLayout,
        items: &[PdfTextItem],
        own_transform: Option<Transform>,
    ) -> WriteResult<()> {
        let from_page = self.object.transform.try_inverse();
        let from_page = from_page.map_err(|_| WriteError::UnusableTransform)?;
        let mut pen: Option<Transform> = None;
        for part in &layout.parts {
            let mut matrix = part.text_matrix(&self.text.start.matrix, &from_page);
            self.select_part_color(part);
            // A gap at the end of what an operator shows would not count as a space between words,
            // so text in another font is placed by itself.
            let is_own = match &part.content {
                PlacedContent::Kept { .. } => true,
                PlacedContent::New(new) => matches!(new.content, PreparedContent::Own(_)),
            };
            let distance = pen
                .filter(|_| is_own && self.is_own_font)
                .and_then(|pen| self.distance_on_line(&pen, &matrix));
            match distance {
                Some(distance) => self.move_by(distance),
                None => {
                    self.flush();
                    let matrix = match own_transform {
                        Some(transform) => transform.post_concatenated(&matrix),
                        None => matrix,
                    };
                    self.patch
                        .push(PdfOperatorVariant::SetTextMatrix { matrix });
                }
            }
            let distance = match &part.content {
                PlacedContent::Kept { glyphs, .. } => {
                    let start = CutEnd::before(self.text, glyphs.start);
                    let end = CutEnd::after_previous(self.text, glyphs.end);
                    let (start, end) = start.zip(end).ok_or(WriteError::UnknownText)?;
                    self.return_to_own_font()?;
                    self.keep(items, start.boundary, end.boundary);
                    self.along_line(end.offset.x - start.offset.x, end.offset.y - start.offset.y)
                }
                PlacedContent::New(new) => {
                    self.show_prepared(new.content.clone())?;
                    self.along_line(new.width, -new.width)
                }
            };
            matrix.post_translate(distance.x, distance.y);
            pen = Some(matrix);
        }
        self.return_to_own_font()?;
        self.flush();
        self.return_to_own_color();
        Ok(())
    }

    /// The distance `x` for text that runs from left to right, or `y` for text from top to bottom.
    fn along_line(&self, x: f32, y: f32) -> Point {
        if self.text.is_horizontal() {
            Point::new(x, 0.0)
        } else {
            Point::new(0.0, y)
        }
    }

    /// Selects the color of `part`, or that of the object if it has none.
    fn select_part_color(&mut self, part: &PlacedText) {
        if part.color == self.part_color {
            return;
        }
        self.flush();
        match &part.color {
            Some(color) => {
                let target = self.color_target();
                self.patch
                    .content
                    .select_color(color, target, self.context.resources);
                self.part_color = part.color.clone();
            }
            None => self.return_to_own_color(),
        }
    }

    /// Selects the color of the object again after a part in another one.
    fn return_to_own_color(&mut self) {
        if self.part_color.take().is_none() {
            return;
        }
        let target = self.color_target();
        let style = &self.edit.style;
        let (new, before) = match target {
            PaintTarget::Fill => (&style.fill, self.object.fill),
            PaintTarget::Stroke => (&style.stroke, self.object.stroke),
        };
        match new {
            Some(color) => self
                .patch
                .content
                .select_color(color, target, self.context.resources),
            None => self.patch.restore_color(before, target),
        }
    }

    /// What the color of the text is for: its outline, if it only has that.
    fn color_target(&self) -> PaintTarget {
        self.object.color_target()
    }

    /// How far `next` is from `pen` along the line, in text space, or `None` when it is on another
    /// line or has another size. Both map text space, with its origin where text is shown, to user space.
    fn distance_on_line(&self, pen: &Transform, next: &Transform) -> Option<Point> {
        let relative = pen.try_inverse().ok()?.post_concatenated(next);
        if (relative.sx - 1.0).abs() > LARGEST_SHIFT {
            return None;
        }
        let across = if self.text.is_horizontal() {
            relative.ty
        } else {
            relative.tx
        };
        let is_level = across.abs() <= LARGEST_SHIFT * self.font_size().abs();
        is_level.then(|| self.along_line(relative.tx, relative.ty))
    }

    /// Keeps the part of `items` from `start` to `end`.
    fn keep(&mut self, items: &[PdfTextItem], start: CodeBoundary, end: CodeBoundary) {
        for (index, item) in items.iter().enumerate() {
            match item {
                PdfTextItem::Adjustment(_) => {
                    let position = CodeBoundary {
                        item: index,
                        byte: 0,
                    };
                    if (start..end).contains(&position) {
                        self.items.push(item.clone());
                    }
                }
                PdfTextItem::Text(codes) => {
                    if index < start.item || index > end.item {
                        continue;
                    }
                    let first = if index == start.item { start.byte } else { 0 };
                    let last = if index == end.item {
                        end.byte
                    } else {
                        codes.len()
                    };
                    let kept = codes.get(first..last).unwrap_or_default();
                    if !kept.is_empty() {
                        let kept = InlineBytes::from_bytes(kept);
                        self.items.push(PdfTextItem::Text(kept));
                    }
                }
            }
        }
    }

    /// Shows the new text of `edit` in the first font that has all its characters, or else in
    /// several.
    fn show_replacement(&mut self, edit: &TextEdit) -> WriteResult<()> {
        let text = edit.replacement.replace(char::is_whitespace, " ");
        if text.is_empty() {
            return Ok(());
        }
        let operators = &self.patch.source().operators;
        let fonts = self.context.replacement_fonts(
            operators,
            self.text,
            self.font_size(),
            edit.fallback,
        )?;
        for run in fonts.choose(&text, self.context.assets)? {
            let prepared = fonts.prepare(
                &run.font,
                &run.text,
                Direction::LeftToRight,
                self.context.assets,
            )?;
            self.show_prepared(prepared.content)?;
        }
        self.return_to_own_font()
    }

    /// Shows new text, and leaves its font selected.
    fn show_prepared(&mut self, content: PreparedContent) -> WriteResult<()> {
        match content {
            PreparedContent::Own(items) => {
                self.return_to_own_font()?;
                self.items.extend(items);
            }
            PreparedContent::Embedded(shaped) => {
                self.flush();
                self.context.assets.fonts.record_usage(&shaped)?;
                let name = self.context.resources.name(shaped.font);
                self.select_font(name);
                let program = self.context.assets.fonts.get(shaped.font)?;
                TextOperators::new(&mut self.patch.content, program, shaped.size).show(&shaped)?;
                // Shaping can raise glyphs, as for marks above letters.
                let rise = self.text.parameters.rise;
                self.patch.push(PdfOperatorVariant::SetTextRise { rise });
                self.is_own_font = false;
            }
            PreparedContent::Standard { font, items } => {
                let assets = &mut *self.context.assets;
                let font = assets.fonts.standard(font, &mut assets.objects)?;
                let name = self.context.resources.name(font);
                self.show_in_font(name, items);
            }
            PreparedContent::Page { name, items } => self.show_in_font(name, items),
        }
        Ok(())
    }

    /// Shows `items` in the font resource `name`, and leaves that selected.
    fn show_in_font(&mut self, name: PdfName, items: Vec<PdfTextItem>) {
        self.flush();
        self.select_font(name);
        self.items.extend(items);
        self.flush();
        self.is_own_font = false;
    }

    /// Selects the font of the text again after new text in another one.
    fn return_to_own_font(&mut self) -> WriteResult<()> {
        if !self.is_own_font {
            self.select_own_font()?;
            self.is_own_font = true;
        }
        Ok(())
    }

    /// The font the text is shown in.
    fn own_font(&self) -> WriteResult<&'patch TextFont> {
        self.text.font.as_ref().ok_or(WriteError::UnknownText)
    }

    /// Selects the font of the text, at its new size if it has one.
    fn select_own_font(&mut self) -> WriteResult<()> {
        let operator = self.own_font()?.operator;
        match self.patch.existing(operator) {
            Some(PdfOperatorVariant::SetFont { name, .. }) => self.select_font(name.clone()),
            _ => self.patch.repeat_one(operator),
        }
        Ok(())
    }

    /// Selects the font resource `name`.
    fn select_font(&mut self, name: PdfName) {
        let size = self.font_size();
        self.patch.push(PdfOperatorVariant::SetFont { name, size });
    }

    /// The font size, after the changes.
    fn font_size(&self) -> f32 {
        let size = self.edit.style.font_size;
        size.unwrap_or(self.text.parameters.font_size)
    }

    /// Continues where the text ended before it was moved, on the same line as before.
    fn return_to_end(&mut self) -> WriteResult<()> {
        let line = self.text.end.line_matrix;
        let to_line = line
            .try_inverse()
            .map_err(|_| WriteError::UnusableTransform)?;
        self.patch
            .push(PdfOperatorVariant::SetTextMatrix { matrix: line });
        let mut from_line_start = self.text.end.matrix;
        from_line_start.concat(&to_line);
        let distance = Point::new(from_line_start.tx, from_line_start.ty);
        // The original size is selected again by now.
        self.push_adjustment(distance, self.text.parameters.font_size);
        self.flush();
        Ok(())
    }

    /// The distance from the start of the text to its end, in text space.
    fn shown_distance(&self) -> Point {
        let Ok(to_start) = self.text.start.matrix.try_inverse() else {
            return Point::default();
        };
        let mut relative = self.text.end.matrix;
        relative.concat(&to_start);
        Point::new(relative.tx, relative.ty)
    }

    /// Moves what is shown next by `distance`, in text space.
    fn move_by(&mut self, distance: Point) {
        self.push_adjustment(distance, self.font_size());
    }

    /// Appends the adjustment that moves by `distance` at the font size `size`.
    fn push_adjustment(&mut self, distance: Point, size: f32) {
        let parameters = TextParameters {
            font_size: size,
            ..self.text.parameters
        };
        let adjustment = parameters.adjustment_for(distance, self.text.writing_mode());
        if let Some(adjustment) = adjustment.filter(|adjustment| *adjustment != 0.0) {
            self.items.push(PdfTextItem::Adjustment(adjustment));
        }
    }

    /// Writes the collected strings and adjustments.
    fn flush(&mut self) {
        if self.items.is_empty() {
            return;
        }
        let elements = mem::take(&mut self.items);
        self.patch
            .push(PdfOperatorVariant::ShowTextArray { elements });
    }
}
