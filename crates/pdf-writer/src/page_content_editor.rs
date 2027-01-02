//! Changes to what an existing page draws.

use std::ops::Range;

use pdf_font_embedding::EmbeddedFont;
use pdf_graphics::{
    DisplayedBox, PaintTarget, QuarterTurn, Size, rect::Rect, transform::Transform,
};
use pdf_image::ImageXObject;
use pdf_object_writer::ObjectRef;
use pdf_page_content::{
    ColorSource, GlyphPosition, LineCharacter, PageContent, PageObject, PageObjectId,
    PageObjectKind, ParagraphSpan, TextColumn, TextLine, TextObject, TextSpan,
};
use pdf_text_engine::FontSystem;
use unicode_bidi::BidiInfo;

use crate::{
    common_ends::CommonEnds,
    content_builder::ContentBuilder,
    content_canvas::ContentCanvas,
    content_sections::ContentSections,
    document_assets::DocumentAssets,
    drawing_order::{DrawingOrder, ObjectArranger},
    error::{WriteError, WriteResult},
    marked_page::MarkedPage,
    new_text::NewText,
    object_changes::{ObjectChanges, ObjectCopy},
    object_edit::{ImageFit, ImageReplacement, ObjectEdit, ObjectStyle, TextEdit},
    paragraph_edit::{EditableParagraph, ParagraphEdit, ParagraphReplacement},
    paragraph_reflow::ParagraphReflow,
    paragraph_style::{CharacterStyle, ParagraphChanges, StyledCharacters},
    pasted_objects::PastedObjects,
    placed_text::TextColorTarget,
    replacement_report::{RefusedReplacement, ReplacementReport},
    resource_builder::ResourceBuilder,
    text_rewriter::RewriteContext,
};

/// Changes the objects that a page or form XObject draws, and adds others above them.
///
/// Positions and matrices are in page space, also for the objects of a form.
///
/// The changes are applied together at the end, so [`Self::content`] and the identities in it
/// stay the same until then.
pub struct PageContentEditor<'a> {
    /// The content before the changes.
    content: &'a PageContent,
    /// Its parts.
    sections: &'a ContentSections,
    /// The document.
    assets: &'a mut DocumentAssets,
    /// Loads the fonts of existing text.
    fonts: &'a FontSystem,
    /// The clockwise turn the page is displayed with.
    rotation: QuarterTurn,
    /// The changes.
    changes: PageChanges,
}

/// The changes to the content of a page.
pub(crate) struct PageChanges {
    /// Those to existing objects.
    pub(crate) objects: ObjectChanges,
    /// What is drawn above the existing content.
    pub(crate) added: ContentBuilder,
    /// The resources of the page, including those of `added`.
    pub(crate) resources: ResourceBuilder,
}

impl PageChanges {
    /// Whether nothing changes.
    pub(crate) fn is_empty(&self) -> bool {
        self.objects.is_empty() && self.added.is_empty()
    }
}

/// A change to parts of paragraphs.
enum SpanChange<'a> {
    /// They get this text.
    Replace(&'a str),
    /// They get this look.
    Restyle(&'a CharacterStyle),
}

impl SpanChange<'_> {
    /// The change to `spans`, which are parts of the same paragraph.
    fn to(&self, spans: &[ParagraphSpan]) -> ParagraphChanges {
        let characters = spans.iter().map(|span| span.characters.clone());
        let mut changes = ParagraphChanges::default();
        match self {
            Self::Replace(text) => {
                let new = characters.map(|characters| ParagraphReplacement {
                    characters,
                    text: (*text).to_owned(),
                });
                changes.replacements = new.collect();
            }
            Self::Restyle(style) => {
                let new = characters.map(|characters| StyledCharacters {
                    characters,
                    style: (*style).clone(),
                });
                changes.styles = new.collect();
            }
        }
        changes
    }
}

/// Glyphs of one object that are replaced.
struct GlyphRun {
    /// The object.
    object: PageObjectId,
    /// The glyphs, or an empty range to insert before one.
    glyphs: Range<usize>,
}

impl<'a> PageContentEditor<'a> {
    /// Starts without changes to `content`, which has these `sections` and uses `resources`. It is
    /// that of `page`, or of a form without one, and displayed turned by `rotation`. `fonts` loads
    /// the fonts of its text.
    pub(crate) fn new(
        content: &'a PageContent,
        sections: &'a ContentSections,
        assets: &'a mut DocumentAssets,
        fonts: &'a FontSystem,
        page: Option<MarkedPage>,
        resources: ResourceBuilder,
        rotation: QuarterTurn,
    ) -> Self {
        Self {
            content,
            sections,
            assets,
            fonts,
            rotation,
            changes: PageChanges {
                objects: ObjectChanges::default(),
                added: ContentBuilder::new(page),
                resources,
            },
        }
    }

    /// The content before the changes.
    #[must_use]
    pub fn content(&self) -> &'a PageContent {
        self.content
    }

    /// Whether anything on the page changes.
    #[must_use]
    pub fn has_changes(&self) -> bool {
        !self.changes.is_empty()
    }

    /// The document's fonts and objects, for adding what the changes use.
    pub fn assets(&mut self) -> &mut DocumentAssets {
        self.assets
    }

    /// The changes made.
    pub(crate) fn into_changes(self) -> PageChanges {
        self.changes
    }

    /// Draws above everything on the page, in its unrotated coordinates. What `draw` does to the
    /// graphics state ends with it.
    ///
    /// The new objects are not in [`Self::content`], but can be changed in later edits. In a
    /// tagged document, `draw` should tag what it draws or mark it as an artifact.
    ///
    /// # Errors
    /// Fails without drawing anything when `draw` does, or when this is the content of a form that
    /// is drawn with a transform that cannot be inverted.
    pub fn draw(
        &mut self,
        draw: impl FnOnce(&mut ContentCanvas<'_>) -> WriteResult<()>,
    ) -> WriteResult<()> {
        let place = &self.content.place.transform;
        let from_page = place
            .try_inverse()
            .map_err(|_| WriteError::UnusableTransform)?;
        let is_placed = *place != Transform::identity();
        let PageChanges {
            added, resources, ..
        } = &mut self.changes;
        let drawn = added.operators().len();
        let marked = added.marked().len();
        let result = ContentCanvas::new(self.assets, added, resources).scoped(|canvas| {
            if is_placed {
                canvas.transform(&from_page);
            }
            draw(canvas)
        });
        if result.is_err() {
            added.truncate(drawn);
            let discarded = added.marked().get(marked..).unwrap_or_default();
            self.assets.structure.forget_marked(discarded);
        }
        result
    }

    /// Adds `image` within `bounds`, which are in the unrotated coordinates of the page. It is
    /// upright when the page is displayed.
    ///
    /// # Errors
    /// Fails when `bounds` are empty or not finite.
    pub fn add_image(
        &mut self,
        image: ObjectRef<ImageXObject>,
        bounds: &Rect,
        fit: ImageFit,
    ) -> WriteResult<()> {
        self.draw_displayed(bounds, |size, canvas| {
            let place = Transform::from_scale(size.width, size.height);
            let placed = match fit.placement(canvas.assets().image_size(image), &place) {
                Some(placement) => place.post_concatenated(&placement),
                None => place,
            };
            canvas.draw_image(image, &placed.map_rect(&Rect::new(1.0, 1.0)));
            Ok(())
        })
    }

    /// Adds `text` in `bounds`, which are in the unrotated coordinates of the page. It is upright
    /// when the page is displayed.
    ///
    /// Lines are broken to fit the displayed width and start at the top. Those that do not fit
    /// the height continue below. Each line is an object of its own afterwards.
    ///
    /// # Errors
    /// Fails without adding anything when `bounds` are empty or not finite, the font size is not
    /// positive, a font is not one of the document, or none of them has some of the characters.
    pub fn add_text(&mut self, bounds: &Rect, text: &NewText) -> WriteResult<()> {
        self.draw_displayed(bounds, |size, canvas| text.draw(size, canvas))
    }

    /// Draws `pasted` above everything, mapped through `matrix`, which works in page space.
    ///
    /// # Errors
    /// Fails when `matrix` cannot be inverted or something cannot be written.
    pub(crate) fn paste(
        &mut self,
        pasted: &PastedObjects<'_>,
        matrix: &Transform,
    ) -> WriteResult<()> {
        if matrix.try_inverse().is_err() {
            return Err(WriteError::UnusableTransform);
        }
        self.draw(|canvas| {
            canvas.transform(matrix);
            canvas.draw_pasted(pasted)
        })
    }

    /// Draws upright, as the page is displayed, in the part `bounds` of it. `draw` gets the
    /// displayed size of that part, and draws with the origin at its bottom left corner.
    ///
    /// # Errors
    /// Fails when `bounds` are empty or not finite, or [`Self::draw`] does.
    fn draw_displayed(
        &mut self,
        bounds: &Rect,
        draw: impl FnOnce(Size, &mut ContentCanvas<'_>) -> WriteResult<()>,
    ) -> WriteResult<()> {
        let displayed = DisplayedBox::new(bounds.normalized(), self.rotation)
            .ok_or(WriteError::InvalidPlacement)?;
        self.draw(|canvas| {
            canvas.transform(&displayed.matrix());
            draw(displayed.size(), canvas)
        })
    }

    /// Removes an object. Nothing else moves, except that the space it leaves is not kept
    /// for text that is replaced as well.
    ///
    /// # Errors
    /// Fails when the page has no such object.
    pub fn delete(&mut self, id: PageObjectId) -> WriteResult<()> {
        self.object(id)?;
        self.edit(id).is_deleted = true;
        Ok(())
    }

    /// Maps an object through `matrix`, which works in page space, after the transforms it was
    /// given before.
    ///
    /// # Errors
    /// Fails when the page has no such object, or `matrix` or the transform the object is drawn
    /// with cannot be inverted.
    pub fn transform(&mut self, id: PageObjectId, matrix: &Transform) -> WriteResult<()> {
        self.check_transform(id, matrix)?;
        let transform = self
            .edit(id)
            .transform
            .get_or_insert_with(Transform::identity);
        transform.concat(matrix);
        Ok(())
    }

    /// Draws copies of objects above everything on the page, mapped through `matrix`, which works
    /// in page space. They cover each other as the originals do.
    ///
    /// They look as the originals did before the changes, are on the same layers, and are not in
    /// [`Self::content`], but can be changed in later edits. In a tagged document, they are not
    /// tagged.
    ///
    /// # Errors
    /// Fails without copying anything when the page has no such object, one is clipped by text,
    /// or `matrix` or the transform an object is drawn with cannot be inverted.
    pub fn duplicate(&mut self, ids: &[PageObjectId], matrix: &Transform) -> WriteResult<()> {
        let arranger = ObjectArranger::new(self.content, self.sections, ids)?;
        for id in &arranger.ids {
            self.check_transform(*id, matrix)?;
        }
        arranger.check_copyable()?;
        let copies = arranger.ids.into_iter().map(|object| ObjectCopy {
            object,
            edit: ObjectEdit {
                transform: Some(*matrix),
                ..ObjectEdit::default()
            },
        });
        self.changes.objects.copies.extend(copies);
        Ok(())
    }

    /// Moves objects in the drawing order. They keep covering each other as they do, and nothing
    /// changes when they are where `order` says.
    ///
    /// `order` refers to [`Self::content`]. When an object is reordered twice in one edit, the
    /// last time counts. Of different objects that go to the same place, those moved up last are
    /// above the others, and those moved down last are below them. A text object and content that is tagged together are not divided, so
    /// passing one object can mean passing those that are drawn together with it.
    ///
    /// # Errors
    /// Fails without moving anything when the page has no such object, one is tagged together with
    /// others that are not moved, or text used as a clip is involved.
    pub fn reorder(&mut self, ids: &[PageObjectId], order: DrawingOrder) -> WriteResult<()> {
        let arranger = ObjectArranger::new(self.content, self.sections, ids)?;
        let place = arranger.place(order)?;
        let objects = &mut self.changes.objects;
        match place {
            Some(place) => objects.move_to(arranger.ids, place, order),
            // An earlier call can have moved them away.
            None => objects.moves.retain(|id, _| !arranger.ids.contains(id)),
        }
        Ok(())
    }

    /// Changes the look of text or a path.
    ///
    /// # Errors
    /// Fails when the page has no such object, or it has nothing `style` can change. Also fails
    /// for the color of text in a form that inherits its color from the content around the form.
    pub fn restyle(&mut self, id: PageObjectId, style: ObjectStyle) -> WriteResult<()> {
        let object = self.object(id)?;
        let font_size = match (&object.kind, style.font_size) {
            (PageObjectKind::Path(_) | PageObjectKind::Text(_), None) => None,
            (PageObjectKind::Text(text), Some(size)) => {
                if !self.has_named_font(text) {
                    return Err(WriteError::UneditableObject("its font has no name"));
                }
                if self.changes.objects.changes_paragraph_of(id) {
                    return Err(WriteError::UneditableObject("its text is laid out again"));
                }
                // The text matrix keeps scaling the text.
                let factor = size / object.font_size().unwrap_or_default();
                let size = text.parameters.font_size * factor;
                if !size.is_finite() || size == 0.0 {
                    return Err(WriteError::UneditableObject("its size cannot be changed"));
                }
                Some(size)
            }
            _ => return Err(WriteError::UneditableObject("it has no such style")),
        };
        if matches!(object.kind, PageObjectKind::Text(_)) {
            self.check_restorable(style.fill.is_some(), object.fill)?;
            self.check_restorable(style.stroke.is_some(), object.stroke)?;
        }
        let edited = &mut self.edit(id).style;
        edited.fill = style.fill.or_else(|| edited.fill.take());
        edited.stroke = style.stroke.or_else(|| edited.stroke.take());
        edited.font_size = font_size.or(edited.font_size);
        Ok(())
    }

    /// Draws `image` in the place of the image `id`. Other uses of the replaced image stay.
    ///
    /// # Errors
    /// Fails when the page has no such object, or it is not an image.
    pub fn replace_image(
        &mut self,
        id: PageObjectId,
        image: ObjectRef<ImageXObject>,
        fit: ImageFit,
    ) -> WriteResult<()> {
        if !matches!(self.object(id)?.kind, PageObjectKind::Image) {
            return Err(WriteError::UneditableObject("it is not an image"));
        }
        self.edit(id).image = Some(ImageReplacement { image, fit });
        Ok(())
    }

    /// Shows only the part of the image `id` within `visible`, and of the image that replaces it.
    ///
    /// `visible` is in the unit square that the image fills: its corners (0, 0) and (1, 1) are the
    /// lower left and upper right ones of the image, however it is turned on the page. What is
    /// outside the square is ignored. The rest of the image is hidden, not removed, and moves
    /// along with it later. Cropping again can only hide more.
    ///
    /// # Errors
    /// Fails when the page has no such object, it is not an image, or `visible` is not finite or
    /// shows nothing of it.
    pub fn crop_image(&mut self, id: PageObjectId, visible: &Rect) -> WriteResult<()> {
        if !matches!(self.object(id)?.kind, PageObjectKind::Image) {
            return Err(WriteError::UneditableObject("it is not an image"));
        }
        if !visible.normalized().is_valid() {
            return Err(WriteError::InvalidCrop);
        }
        let edit = self.changes.objects.edits.get(&id);
        let shown = edit.and_then(|edit| edit.crop).unwrap_or(Rect::UNIT_RECT);
        let crop = shown.intersection(visible).ok_or(WriteError::InvalidCrop)?;
        self.edit(id).crop = Some(crop);
        Ok(())
    }

    /// Replaces the characters of `span` by `replacement`. An empty span inserts it.
    ///
    /// What both have in common at the start and the end is left as it is.
    ///
    /// The new text looks like the first character it replaces, and is drawn in the same font
    /// if that has all its characters. Otherwise `fallback` draws it, or else a standard font that
    /// viewers supply, or a fallback font of the font system. When none has all the characters,
    /// each is drawn in the first font that has it. Text that the same operator shows after it
    /// moves along; the rest of the line stays where it is.
    ///
    /// # Errors
    /// Fails when there is no such span, another replacement overlaps it, or it or the new text
    /// runs from right to left or top to bottom. When no font has some of the characters, the
    /// edit of the page fails.
    pub fn replace_text(
        &mut self,
        span: &TextSpan,
        replacement: &str,
        fallback: Option<ObjectRef<EmbeddedFont>>,
    ) -> WriteResult<()> {
        let line = self
            .content
            .lines
            .get(span.line)
            .ok_or(WriteError::UnknownText)?;
        let removed = line
            .text_in(span.characters.clone())
            .ok_or(WriteError::UnknownText)?;
        let common = CommonEnds::new(&removed, replacement);
        let changed = common.trim(&span.characters);
        // A glyph that shows several characters can only be replaced as a whole.
        let characters = line.whole_glyphs(&changed);
        let before = line.text_in(characters.start..changed.start);
        let after = line.text_in(changed.end..characters.end);
        let (before, after) = before.zip(after).unwrap_or_default();
        let replacement = before + &common.trim_text(replacement);
        let span = TextSpan {
            line: span.line,
            characters,
        };
        let removed = line
            .characters
            .get(span.characters.clone())
            .unwrap_or_default();
        if removed.is_empty() && replacement.is_empty() {
            return Ok(());
        }
        let removed_text: String = removed.iter().map(|found| found.character).collect();
        for text in [&removed_text, &replacement] {
            if BidiInfo::new(text, None).has_rtl() {
                return Err(WriteError::UneditableObject("its text runs right to left"));
            }
        }

        let runs = glyph_runs(line, &span)?;
        // All are checked first, so that a failure leaves no part of the change behind.
        for run in &runs {
            self.check_text_edit(run)?;
        }
        let last = runs.len().saturating_sub(1);
        for (index, run) in runs.into_iter().enumerate() {
            let is_first = index == 0;
            let mut text = String::new();
            if is_first {
                text.push_str(&replacement);
            }
            if index == last {
                text.push_str(&after);
            }
            let is_gap = |character: Option<&LineCharacter>| {
                character.is_some_and(|character| character.glyph.is_none())
            };
            let edit = TextEdit {
                glyphs: run.glyphs,
                removes_gap_before: is_first && is_gap(removed.first()),
                removes_gap_after: index == last && is_gap(removed.last()),
                replacement: text,
                fallback,
                holds_position: !is_first,
            };
            let edits = &mut self.edit(run.object).text;
            let index = edits.partition_point(|other| other.glyphs.start < edit.glyphs.start);
            edits.insert(index, edit);
        }
        Ok(())
    }

    /// Replaces parts of the paragraph of `column` with this `index`, and breaks its lines again.
    /// The column is one of those of [`Self::content`]; its
    /// [`paragraph_text`](PageContent::paragraph_text) has the characters that `replacements` refer
    /// to.
    ///
    /// The new text looks as that of [`Self::replace_text`] does. The paragraph keeps its width and
    /// alignment. Lines before the first change stay as they are, and so do those after the last
    /// one from where a line starts as before, except that they move up or down with the text.
    /// Lines are added below the paragraph, over anything that is there: other paragraphs, and
    /// lines and areas drawn around the text, such as those of links, stay where they are.
    ///
    /// Text that is read from right to left, also as part of other text, is given in the order it is
    /// read in. Words whose letters are joined, as in Arabic, are replaced as a whole and need a font
    /// that is embedded while editing or a fallback font. Text from top to bottom stays upright.
    ///
    /// A hyphen between small letters that ended a line is removed when the word is whole again,
    /// also from words that always have one.
    ///
    /// # Errors
    /// Fails without changing anything when there is no such text, replacements overlap, the
    /// paragraph is changed already, or it is text that cannot be laid out again: text that is
    /// drawn twice, and list markers. The edit of the page fails when no font has some of the
    /// characters, or text would leave the clip it is drawn in.
    pub fn replace_in_paragraph(
        &mut self,
        column: &TextColumn,
        index: usize,
        replacements: &[ParagraphReplacement],
        fallback: Option<ObjectRef<EmbeddedFont>>,
    ) -> WriteResult<()> {
        let changes = ParagraphChanges {
            replacements: replacements.to_vec(),
            ..ParagraphChanges::default()
        };
        self.change_paragraph(column, index, &changes, fallback)
    }

    /// Changes the text and look of the paragraph of `column` with this `index`. `column` is one of
    /// the [`text_columns`](PageContent::text_columns) of [`Self::content`], or of its
    /// [`corrected_columns`](PageContent::corrected_columns).
    ///
    /// Text is replaced as [`Self::replace_in_paragraph`] does. Lines are broken again from the
    /// first one with other text or characters of another size or font. When only colors, the
    /// alignment or the spacing change, each line keeps its text. Lines with larger or smaller text
    /// get that much more or less space.
    ///
    /// `fallback` also draws text in another weight that the fonts for it lack.
    ///
    /// # Errors
    /// Fails as [`Self::replace_in_paragraph`] does, and for a font size or line spacing that is not
    /// positive, list markers that would need more space, and new colors of text in a form that
    /// inherits its color from the content around the form.
    pub fn change_paragraph(
        &mut self,
        column: &TextColumn,
        index: usize,
        changes: &ParagraphChanges,
        fallback: Option<ObjectRef<EmbeddedFont>>,
    ) -> WriteResult<()> {
        let paragraph = column.paragraphs.get(index);
        let paragraph = paragraph.ok_or(WriteError::UnknownText)?;
        let paragraph = EditableParagraph::read(self.content, column, paragraph)?;
        let edit = paragraph.change(changes, fallback)?;
        if let Some(edit) = &edit {
            self.check_paragraph_edit(edit)?;
        }
        self.changes.objects.paragraphs.extend(edit);
        Ok(())
    }

    /// Fails when text that `edit` changes is changed already.
    fn check_paragraph_edit(&self, edit: &ParagraphEdit) -> WriteResult<()> {
        let changes = &self.changes.objects;
        for id in edit.text.objects() {
            let edited = changes.edits.get(&id);
            if changes.changes_paragraph_of(id)
                || edited.is_some_and(|edited| !edited.text.is_empty())
            {
                return Err(WriteError::OverlappingTextEdits);
            }
            if edited.is_some_and(|edited| edited.style.font_size.is_some()) {
                return Err(WriteError::UneditableObject("its size is changed as well"));
            }
            if edit.recolors() {
                let object = self.object(id)?;
                let source = match object.color_target() {
                    PaintTarget::Fill => object.fill,
                    PaintTarget::Stroke => object.stroke,
                };
                self.check_restorable(true, source)?;
            }
        }
        Ok(())
    }

    /// Replaces the characters of each of `spans`, such as those that
    /// [`PageContent::find_in_paragraphs`] found, by `replacement`. The lines of the paragraphs they
    /// are in are broken again, as [`Self::replace_in_paragraph`] does.
    ///
    /// Those that cannot be replaced stay as they are, without affecting the others, and are
    /// returned with the reason. That includes new text that no font can draw or that would leave
    /// the clip it is drawn in.
    pub fn replace_text_reflowed(
        &mut self,
        spans: &[ParagraphSpan],
        replacement: &str,
        fallback: Option<ObjectRef<EmbeddedFont>>,
    ) -> ReplacementReport {
        self.change_spans(spans, &SpanChange::Replace(replacement), fallback)
    }

    /// Changes the look of the characters of each of `spans`, such as those that
    /// [`PageContent::find_in_paragraphs`] found, as [`Self::change_paragraph`] does.
    ///
    /// Those that cannot be changed stay as they are, without affecting the others, and are
    /// returned with the reason.
    pub fn restyle_text_reflowed(
        &mut self,
        spans: &[ParagraphSpan],
        style: &CharacterStyle,
        fallback: Option<ObjectRef<EmbeddedFont>>,
    ) -> ReplacementReport {
        self.change_spans(spans, &SpanChange::Restyle(style), fallback)
    }

    /// Makes `change` to each of `spans` for which that is possible.
    fn change_spans(
        &mut self,
        spans: &[ParagraphSpan],
        change: &SpanChange<'_>,
        fallback: Option<ObjectRef<EmbeddedFont>>,
    ) -> ReplacementReport {
        let mut report = ReplacementReport::default();
        if spans.is_empty() {
            return report;
        }
        let columns = self.content.text_columns();
        let mut spans = spans.to_vec();
        spans.sort_by(|span, other| {
            let by_paragraph = span.paragraph.cmp(&other.paragraph);
            by_paragraph.then(span.characters.start.cmp(&other.characters.start))
        });
        for spans in spans.chunk_by(|span, next| span.paragraph == next.paragraph) {
            let Some(ParagraphSpan { paragraph, .. }) = spans.first() else {
                continue;
            };
            match EditableParagraph::find(self.content, &columns, *paragraph) {
                Ok(paragraph) => {
                    self.change_paragraph_spans(&paragraph, spans, change, fallback, &mut report);
                }
                Err(reason) => report.refused.push(RefusedReplacement {
                    spans: spans.to_vec(),
                    reason,
                }),
            }
        }
        report
    }

    /// Makes `change` to those of `spans`, which are parts of `paragraph`, that it can be made to,
    /// and adds what became of them to `report`.
    fn change_paragraph_spans(
        &mut self,
        paragraph: &EditableParagraph<'_>,
        spans: &[ParagraphSpan],
        change: &SpanChange<'_>,
        fallback: Option<ObjectRef<EmbeddedFont>>,
        report: &mut ReplacementReport,
    ) {
        let mut accepted = spans.to_vec();
        let edit = match self.try_changes(paragraph, &change.to(&accepted), fallback) {
            Ok(edit) => edit,
            Err(_) => {
                // Adding them one by one tells which are refused.
                accepted.clear();
                let mut last = None;
                for span in spans {
                    accepted.push(span.clone());
                    match self.try_changes(paragraph, &change.to(&accepted), fallback) {
                        Ok(edit) => last = edit,
                        Err(reason) => {
                            report.refused.push(RefusedReplacement {
                                spans: accepted.pop().into_iter().collect(),
                                reason,
                            });
                        }
                    }
                }
                last
            }
        };
        report.replaced = report.replaced.saturating_add(accepted.len());
        self.changes.objects.paragraphs.extend(edit);
    }

    /// Prepares to make `changes` to `paragraph`; `None` when they change nothing.
    ///
    /// # Errors
    /// Fails when the paragraph cannot be laid out with them, or is changed already.
    fn try_changes(
        &mut self,
        paragraph: &EditableParagraph<'_>,
        changes: &ParagraphChanges,
        fallback: Option<ObjectRef<EmbeddedFont>>,
    ) -> WriteResult<Option<ParagraphEdit>> {
        let Some(edit) = paragraph.change(changes, fallback)? else {
            return Ok(None);
        };
        self.check_paragraph_edit(&edit)?;
        // The fonts are chosen again when the change is made.
        let log = self.assets.font_log.take();
        let mut context = RewriteContext {
            assets: self.assets,
            resources: &mut self.changes.resources,
            fonts: self.fonts,
        };
        let laid_out = ParagraphReflow::new(self.content, &edit)
            .and_then(|reflow| reflow.lay_out(&mut context));
        self.assets.font_log = log;
        laid_out?;
        Ok(Some(edit))
    }

    /// Fails when the glyphs of `run` cannot be replaced, or already are.
    fn check_text_edit(&self, run: &GlyphRun) -> WriteResult<()> {
        let PageObjectKind::Text(text) = &self.object(run.object)?.kind else {
            return Err(WriteError::UnknownText);
        };
        if !text.is_horizontal() {
            return Err(WriteError::UneditableObject("its text runs top to bottom"));
        }
        let Range { start, end } = run.glyphs;
        let overlaps = |other: &TextEdit| {
            other.glyphs.start == start || (other.glyphs.start < end && start < other.glyphs.end)
        };
        if self.changes.objects.changes_paragraph_of(run.object) {
            return Err(WriteError::OverlappingTextEdits);
        }
        let edited = self.changes.objects.edits.get(&run.object);
        if edited.is_some_and(|edited| edited.text.iter().any(overlaps)) {
            return Err(WriteError::OverlappingTextEdits);
        }
        Ok(())
    }

    /// Fails when a color `is_changed` for some text but the one before, which `source` set, cannot
    /// be selected again for the text after it.
    fn check_restorable(&self, is_changed: bool, source: ColorSource) -> WriteResult<()> {
        if is_changed && source.space.is_none() && !self.content.place.starts_black {
            return Err(WriteError::UneditableObject(
                "its color is set outside of the form",
            ));
        }
        Ok(())
    }

    /// Whether the font of `text` was selected by its resource name.
    fn has_named_font(&self, text: &TextObject) -> bool {
        use pdf_content_stream_operators::variants::PdfOperatorVariant::SetFont;
        let Some(font) = &text.font else {
            return false;
        };
        let selected = self.content.stream.operators.get(font.operator);
        selected.is_some_and(|selected| matches!(selected, SetFont { .. }))
    }

    /// The object `id`.
    fn object(&self, id: PageObjectId) -> WriteResult<&'a PageObject> {
        self.content
            .object(id)
            .ok_or(WriteError::UnknownPageObject(id))
    }

    /// The changes to the object `id`.
    fn edit(&mut self, id: PageObjectId) -> &mut ObjectEdit {
        self.changes.objects.edits.entry(id).or_default()
    }

    /// Fails when the page has no object `id`, or `matrix` or the transform the object is drawn
    /// with cannot be inverted.
    fn check_transform(&self, id: PageObjectId, matrix: &Transform) -> WriteResult<()> {
        let object = self.object(id)?;
        let text_matrix = match &object.kind {
            PageObjectKind::Text(text) => text.start.matrix,
            _ => Transform::identity(),
        };
        let mut transforms = [matrix, &object.transform, &text_matrix].into_iter();
        if transforms.any(|transform| transform.try_inverse().is_err()) {
            return Err(WriteError::UnusableTransform);
        }
        Ok(())
    }
}

/// The glyphs that show `span` of `line`, by object. When none do, the place to insert text.
fn glyph_runs(line: &TextLine, span: &TextSpan) -> WriteResult<Vec<GlyphRun>> {
    let Range { start, end } = span.characters;
    let removed = line.characters.get(start..end).unwrap_or_default();
    let positions: Vec<GlyphPosition> = removed.iter().filter_map(|found| found.glyph).collect();
    if positions.is_empty() {
        let before = line.characters.get(..start).unwrap_or_default();
        let after = line.characters.get(end..).unwrap_or_default();
        let previous = before.iter().rev().find_map(|found| found.glyph);
        let next = after.iter().find_map(|found| found.glyph);
        let insertion = match (previous, next) {
            (Some(previous), _) => GlyphPosition {
                glyph: previous.glyph.saturating_add(1),
                ..previous
            },
            (None, Some(next)) => next,
            (None, None) => return Err(WriteError::UnknownText),
        };
        return Ok(vec![GlyphRun {
            object: insertion.object,
            glyphs: insertion.glyph..insertion.glyph,
        }]);
    }
    let runs = positions.chunk_by(|glyph, next| glyph.object == next.object);
    let runs = runs.filter_map(|run| {
        let (first, last) = (run.first()?, run.last()?);
        Some(GlyphRun {
            object: first.object,
            glyphs: first.glyph..last.glyph.saturating_add(1),
        })
    });
    Ok(runs.collect())
}
