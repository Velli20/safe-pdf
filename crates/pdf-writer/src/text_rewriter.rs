//! New operators for text that was changed.

use std::{mem, sync::Arc};

use pdf_content_stream_operators::{PdfTextItem, variants::PdfOperatorVariant};
use pdf_font::{Standard14Font, pdf_font_handle::PdfFontHandle};
use pdf_font_embedding::{EmbeddedFont, StandardFont};
use pdf_graphics::{PaintTarget, point::Point, transform::Transform};
use pdf_object_reader::{
    inline_bytes::InlineBytes, object_variant::ObjectVariant, pdf_name::PdfName,
};
use pdf_object_writer::ObjectRef;
use pdf_page_content::{PageObject, TextFont, TextObject};
use pdf_text_engine::{FontSystem, text_parameters::TextParameters};

use crate::{
    content_patch::ContentPatch,
    divided_text::FontRun,
    document_assets::DocumentAssets,
    error::{WriteError, WriteResult},
    fallback_fonts::FallbackFonts,
    object_edit::{CodeBoundary, ObjectEdit, TextEdit},
    resource_builder::{ResourceBuilder, ResourceCategory},
    text_operators::TextOperators,
};

/// The width of a space shown as a gap, in thousandths of the font size, for fonts without a
/// glyph for it.
const SPACE_WIDTH: f32 = 280.0;

/// What new content uses.
pub(crate) struct RewriteContext<'a> {
    /// The objects and embedded fonts of the document.
    pub(crate) assets: &'a mut DocumentAssets,
    /// The resources of the page.
    pub(crate) resources: &'a mut ResourceBuilder,
    /// Loads fonts and tells what they can draw.
    pub(crate) fonts: &'a FontSystem,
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
        self.show_changed(operator)?;
        if own_transform.is_some() {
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
        let matrix = match self.own_transform()? {
            Some(transform) => transform.post_concatenated(&start),
            None => start,
        };
        self.patch.push(PdfOperatorVariant::BeginText);
        self.set_spacing(operator);
        self.patch
            .push(PdfOperatorVariant::SetTextMatrix { matrix });
        self.show_changed(operator)?;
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

    /// Shows what `operator` does in the new look, and returns to the old one.
    fn show_changed(&mut self, operator: &PdfOperatorVariant) -> WriteResult<()> {
        let style = &self.edit.style;
        self.patch.select_colors(style, self.context.resources);
        if style.font_size.is_some() {
            self.select_own_font()?;
        }

        self.show(operator.shown_text().unwrap_or_default())?;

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
        let own = self.own_font()?;
        if self.show_own(&text)? {
            return Ok(());
        }
        for font in self.own_embedded_font().into_iter().chain(edit.fallback) {
            if self.show_embedded(font, &text)? {
                return self.select_own_font();
            }
        }
        let standard = self.standard_font(&own.handle)?;
        if self.show_standard(&standard, &text)? {
            return self.select_own_font();
        }
        let fallback = FallbackFonts::load(self.context.fonts, &text);
        if let Some(index) = fallback.covering(&text)?
            && self.show_fallback(&fallback, index, &text)?
        {
            return self.select_own_font();
        }
        self.show_divided(&text, edit, &standard, &fallback)
    }

    /// Shows `text`, which no font has all characters of, in several fonts.
    fn show_divided(
        &mut self,
        text: &str,
        edit: &TextEdit,
        standard: &LoadedStandardFont,
        fallback: &FallbackFonts,
    ) -> WriteResult<()> {
        let own = self.own_font()?;
        let embedded = self.own_embedded_font().into_iter().chain(edit.fallback);
        let mut fonts = vec![RunFont::Own];
        fonts.extend(embedded.map(RunFont::Embedded));
        fonts.push(RunFont::Standard);
        let runs = FontRun::divide(text, |cluster, previous| {
            // Spaces do not divide words of the same font.
            let previous = previous.filter(|_| cluster == " ");
            for font in previous.into_iter().chain(&fonts).copied() {
                let has_cluster = match font {
                    RunFont::Own => self.can_show(&own.handle, cluster)?,
                    RunFont::Standard => self.can_show(&standard.handle, cluster)?,
                    RunFont::Embedded(font) => {
                        let shaped = self.context.assets.shape(font, self.font_size(), cluster)?;
                        shaped.is_complete()
                    }
                    RunFont::Fallback(index) => fallback.has(index, cluster)?,
                };
                if has_cluster {
                    return Ok(Some(font));
                }
            }
            Ok(fallback.covering(cluster)?.map(RunFont::Fallback))
        })?;
        for (index, run) in runs.iter().enumerate() {
            // Neighboring runs have different fonts, and the font of the text is selected first.
            if index > 0 && run.font == RunFont::Own {
                self.select_own_font()?;
            }
            let is_shown = match run.font {
                RunFont::Own => self.show_own(&run.text)?,
                RunFont::Embedded(font) => self.show_embedded(font, &run.text)?,
                RunFont::Standard => self.show_standard(standard, &run.text)?,
                RunFont::Fallback(index) => self.show_fallback(fallback, index, &run.text)?,
            };
            if !is_shown {
                return Err(WriteError::UndrawableText(run.text.clone()));
            }
        }
        if runs.last().is_some_and(|run| run.font != RunFont::Own) {
            self.select_own_font()?;
        }
        Ok(())
    }

    /// Whether `font`, which is not embedded while editing, has all of `text`.
    fn can_show(&self, font: &PdfFontHandle, text: &str) -> WriteResult<bool> {
        Ok(self.context.fonts.show_in(font, text)?.is_some())
    }

    /// Embeds the font of `fallback` at `index` and shows `text` in it, unless it lacks a
    /// character.
    fn show_fallback(
        &mut self,
        fallback: &FallbackFonts,
        index: usize,
        text: &str,
    ) -> WriteResult<bool> {
        let Some(source) = fallback.source(index) else {
            return Ok(false);
        };
        let font = self.context.assets.embed_font(source.clone())?;
        self.show_embedded(font, text)
    }

    /// Shows `text` in the font of the text, which is selected, unless it lacks a character.
    fn show_own(&mut self, text: &str) -> WriteResult<bool> {
        let own = self.own_font()?;
        let Some(items) = self.context.fonts.show_in(&own.handle, text)? else {
            return Ok(false);
        };
        self.items.extend(items);
        Ok(true)
    }

    /// Shows `text` in the embedded font `font`, unless it lacks a character.
    fn show_embedded(&mut self, font: ObjectRef<EmbeddedFont>, text: &str) -> WriteResult<bool> {
        let shaped = self.context.assets.shape(font, self.font_size(), text)?;
        if !shaped.is_complete() {
            return Ok(false);
        }
        self.flush();
        self.context.assets.fonts.record_usage(&shaped)?;
        let name = self.context.resources.name(font);
        self.select_font(name);
        let program = self.context.assets.fonts.get(font)?;
        TextOperators::new(&mut self.patch.content, program, shaped.size).show(&shaped)?;
        // Shaping can raise glyphs, as for marks above letters.
        let rise = self.text.parameters.rise;
        self.patch.push(PdfOperatorVariant::SetTextRise { rise });
        Ok(true)
    }

    /// Loads the standard font that looks most like `own`.
    fn standard_font(&self, own: &PdfFontHandle) -> WriteResult<LoadedStandardFont> {
        let font = match own.spec().substitute_standard14() {
            // They have no letters.
            Standard14Font::Symbol | Standard14Font::ZapfDingbats => Standard14Font::Helvetica,
            font => font,
        };
        let spec = Arc::new(StandardFont(font).spec()?);
        let handle = self.context.fonts.load_pdf_font(spec)?;
        Ok(LoadedStandardFont { font, handle })
    }

    /// Shows `text` in the font `standard`, unless it lacks a character.
    fn show_standard(&mut self, standard: &LoadedStandardFont, text: &str) -> WriteResult<bool> {
        let Some(items) = self.context.fonts.show_in(&standard.handle, text)? else {
            return Ok(false);
        };
        self.flush();
        let assets = &mut *self.context.assets;
        let font = assets.fonts.standard(standard.font, &mut assets.objects)?;
        let name = self.context.resources.name(font);
        self.select_font(name);
        self.items.extend(items);
        self.flush();
        Ok(true)
    }

    /// The font the text is shown in.
    fn own_font(&self) -> WriteResult<&'patch TextFont> {
        self.text.font.as_ref().ok_or(WriteError::UnknownText)
    }

    /// The font of the text, if it was embedded while editing. Unlike the font as it is read
    /// from the page, it still has the glyphs that are not used yet.
    fn own_embedded_font(&self) -> Option<ObjectRef<EmbeddedFont>> {
        let selected = self.patch.existing(self.text.font.as_ref()?.operator)?;
        let PdfOperatorVariant::SetFont { name, .. } = selected else {
            return None;
        };
        let resource = self.context.resources.get(ResourceCategory::Font, name)?;
        let ObjectVariant::Reference(id) = resource else {
            return None;
        };
        let font = ObjectRef::from_id(*id);
        self.context.assets.fonts.get(font).is_ok().then_some(font)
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

/// A standard font that new text can be shown in.
struct LoadedStandardFont {
    /// Which one it is.
    font: Standard14Font,
    /// The font as it is drawn.
    handle: PdfFontHandle,
}

/// A font that part of new text is shown in.
#[derive(Clone, Copy, PartialEq)]
enum RunFont {
    /// The one the text had.
    Own,
    /// One embedded while editing.
    Embedded(ObjectRef<EmbeddedFont>),
    /// The standard font that looks most like that of the text.
    Standard,
    /// The one of the [`FallbackFonts`] at this index.
    Fallback(usize),
}

/// Showing new text in fonts of the document.
trait ShowText {
    /// The strings that show `text` in `font`, or `None` when it lacks a character. Spaces it
    /// has no glyph for become gaps, as many documents show them.
    fn show_in(&self, font: &PdfFontHandle, text: &str) -> WriteResult<Option<Vec<PdfTextItem>>>;
}

impl ShowText for FontSystem {
    fn show_in(&self, font: &PdfFontHandle, text: &str) -> WriteResult<Option<Vec<PdfTextItem>>> {
        let string = |codes: Vec<u8>| PdfTextItem::Text(codes.into());
        if let Some(codes) = self.encode_drawable(font, text)? {
            return Ok(Some(vec![string(codes)]));
        }
        let mut items = Vec::new();
        for (index, word) in text.split(' ').enumerate() {
            if index > 0 {
                items.push(PdfTextItem::Adjustment(-SPACE_WIDTH));
            }
            let Some(codes) = self.encode_drawable(font, word)? else {
                return Ok(None);
            };
            if !codes.is_empty() {
                items.push(string(codes));
            }
        }
        Ok(Some(items))
    }
}
