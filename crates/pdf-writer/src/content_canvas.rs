//! Drawing into a page, form XObject, tiling pattern or annotation appearance.

use pdf_content_stream_operators::{
    marked_content_operators::{BeginMarkedContentWithProps, MarkedContentProperties},
    variants::PdfOperatorVariant,
};
use pdf_font_embedding::ShapedText;
use pdf_graphics::{
    LineStyle, PaintTarget, PathFillType, pdf_path::PdfPath, point::Point, rect::Rect,
    transform::Transform,
};
use pdf_image::ImageXObject;
use pdf_object_reader::{dictionary::Dictionary, object_variant::ObjectVariant, pdf_name::PdfName};
use pdf_object_writer::{ObjectRef, PdfVersion};
use pdf_optional_content::Layer;
use pdf_resources::form::{FormAttributes, FormXObject};
use pdf_structure::{StructureContent, StructureElementId};

use crate::{
    color::ColorSpec,
    content_builder::ContentBuilder,
    document_assets::DocumentAssets,
    drawn_content::DrawnContent,
    error::WriteResult,
    graphics_state::GraphicsState,
    pasted_objects::PastedObjects,
    path_paint::PathPaint,
    pattern::Gradient,
    recognized_text_layer::RecognizedTextLayer,
    resource_builder::{Resource, ResourceBuilder},
    text_operators::TextOperators,
};

/// Decoration that belongs to the page instead of the document's content.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PageArtifact {
    /// A page header.
    Header,
    /// A page footer.
    Footer,
}

impl PageArtifact {
    /// The name PDF gives the kind of artifact.
    fn pdf_name(self) -> &'static [u8] {
        match self {
            Self::Header => b"Header",
            Self::Footer => b"Footer",
        }
    }
}

/// Draws into one content stream.
///
/// Coordinates are PDF user space: the origin is at the bottom left and `y` points up.
/// Changes that must be undone are made by methods taking a closure, so that saves and
/// restores, and the begin and end of marked content, always pair up.
///
/// Drawing leaves the graphics state as it was: only [`Self::transform`], [`Self::clip`] and
/// [`Self::set_graphics_state`] affect what is drawn next. A number that is not finite is
/// reported once the drawing ends.
pub struct ContentCanvas<'a> {
    /// The document drawn into.
    assets: &'a mut DocumentAssets,
    /// The operators drawn so far.
    content: &'a mut ContentBuilder,
    /// The resources named so far.
    resources: &'a mut ResourceBuilder,
}

impl<'a> ContentCanvas<'a> {
    /// Creates a canvas appending to `content` and naming what it uses in `resources`.
    pub(crate) fn new(
        assets: &'a mut DocumentAssets,
        content: &'a mut ContentBuilder,
        resources: &'a mut ResourceBuilder,
    ) -> Self {
        Self {
            assets,
            content,
            resources,
        }
    }

    /// The document's fonts, objects and structure, for shaping text or adding resources
    /// while drawing.
    pub fn assets(&mut self) -> &mut DocumentAssets {
        self.assets
    }

    /// Draws `pasted` in the current user space.
    ///
    /// It becomes a form XObject when the resources here would change how it looks.
    ///
    /// # Errors
    /// Fails when an operand cannot be written or no object numbers are left.
    pub(crate) fn draw_pasted(&mut self, pasted: &PastedObjects<'_>) -> WriteResult<()> {
        let defaults = pasted.resources.default_color_spaces();
        if !pasted.copied.lends_resources && defaults == self.resources.default_color_spaces() {
            for operator in &pasted.copied.operators {
                let mut operator = operator.clone();
                if self
                    .resources
                    .adopt_operator(&mut operator, &pasted.resources)
                {
                    self.content.push(operator);
                }
            }
            return Ok(());
        }
        let mut content = ContentBuilder::default();
        content.extend_from_slice(&pasted.copied.operators);
        let content = DrawnContent {
            operators: content.encode()?.into(),
            resources: pasted.resources.clone(),
        };
        let attributes = FormAttributes {
            bbox: Some(pasted.copied.bounds),
            matrix: Transform::identity(),
            group: None,
        };
        let form = self.assets.add_form(&attributes, &content)?;
        let name = self.resources.name(form);
        self.content
            .push(PdfOperatorVariant::InvokeXObject { name });
        Ok(())
    }

    /// Runs `draw`, then restores the graphics state, including the transform and clip.
    ///
    /// # Errors
    /// Propagates the failure of `draw`.
    pub fn scoped(
        &mut self,
        draw: impl FnOnce(&mut ContentCanvas<'_>) -> WriteResult<()>,
    ) -> WriteResult<()> {
        self.enclosed(
            PdfOperatorVariant::SaveGraphicsState,
            PdfOperatorVariant::RestoreGraphicsState,
            draw,
        )
    }

    /// Maps what is drawn next through `matrix`, before the transforms already in effect.
    pub fn transform(&mut self, matrix: &Transform) {
        self.content
            .push(PdfOperatorVariant::ConcatMatrix { matrix: *matrix });
    }

    /// Restricts what is drawn next to the inside of `path`.
    pub fn clip(&mut self, path: &PdfPath, rule: PathFillType) {
        self.content.append_path(path);
        self.content.push(match rule {
            PathFillType::Winding => PdfOperatorVariant::ClipNonZero,
            PathFillType::EvenOdd => PdfOperatorVariant::ClipEvenOdd,
        });
        self.content.push(PdfOperatorVariant::EndPath);
    }

    /// Applies opacity, blending and masking to what is drawn next.
    pub fn set_graphics_state(&mut self, state: ObjectRef<GraphicsState>) {
        let dict_name = self.resources.name(state);
        self.content
            .push(PdfOperatorVariant::SetGraphicsStateFromDict { dict_name });
    }

    /// Fills and strokes `path`.
    pub fn draw_path(&mut self, path: &PdfPath, paint: &PathPaint) {
        let Some(operator) = paint.operator() else {
            return;
        };
        self.content.push(PdfOperatorVariant::SaveGraphicsState);
        if let Some(fill) = &paint.fill {
            self.set_fill_color(&fill.color);
        }
        if let Some(stroke) = &paint.stroke {
            self.content
                .select_color(&stroke.color, PaintTarget::Stroke, self.resources);
            self.set_line_style(&stroke.line);
        }
        self.content.append_path(path);
        self.content.push(operator);
        self.content.push(PdfOperatorVariant::RestoreGraphicsState);
    }

    /// Draws `text` with its first baseline starting at `origin`, and marks its glyphs as
    /// used so they are kept when the font is subset.
    ///
    /// # Errors
    /// Fails when the text's font is not one of this document. Text shaped for another
    /// document may go unnoticed, since fonts are told apart by their object numbers only.
    pub fn draw_text(
        &mut self,
        text: &ShapedText,
        origin: Point,
        color: &ColorSpec,
    ) -> WriteResult<()> {
        self.assets.fonts.record_usage(text)?;
        let font_name = self.resources.name(text.font);
        self.content.push(PdfOperatorVariant::SaveGraphicsState);
        self.set_fill_color(color);
        self.content.push(PdfOperatorVariant::BeginText);
        self.content.push(PdfOperatorVariant::SetFont {
            name: font_name,
            size: text.size,
        });
        self.content.push(PdfOperatorVariant::SetTextMatrix {
            matrix: Transform::from_translate(origin.x, origin.y),
        });
        let font = self.assets.fonts.get(text.font)?;
        let result = TextOperators::new(self.content, font, text.size).show(text);
        self.content.push(PdfOperatorVariant::EndText);
        self.content.push(PdfOperatorVariant::RestoreGraphicsState);
        result
    }

    /// Draws `layer` invisibly.
    ///
    /// # Errors
    /// Fails when there are too many distinct characters or no object numbers are left.
    pub(crate) fn draw_recognized_text(&mut self, layer: &RecognizedTextLayer) -> WriteResult<()> {
        let DocumentAssets { objects, fonts, .. } = &mut *self.assets;
        let font = fonts.glyphless(objects)?;
        let name = self.resources.name(font.reference());
        self.content.push(PdfOperatorVariant::SaveGraphicsState);
        let result = layer.draw(&name, font, self.content);
        self.content.push(PdfOperatorVariant::RestoreGraphicsState);
        result
    }

    /// Draws `image` stretched over `bounds`.
    pub fn draw_image(&mut self, image: ObjectRef<ImageXObject>, bounds: &Rect) {
        let bounds = bounds.normalized();
        // Images fill the unit square with their top row at y = 1.
        let matrix = Transform::from_row(
            bounds.width(),
            0.0,
            0.0,
            bounds.height(),
            bounds.left,
            bounds.top,
        );
        self.draw_external_object(image, &matrix);
    }

    /// Draws a form XObject with its coordinate system mapped through `matrix`.
    pub fn draw_form(&mut self, form: ObjectRef<FormXObject>, matrix: &Transform) {
        self.draw_external_object(form, matrix);
    }

    /// Paints `gradient` over the current clip.
    pub fn draw_gradient(&mut self, gradient: ObjectRef<Gradient>) {
        let name = self.resources.name(gradient);
        self.content.push(PdfOperatorVariant::PaintShading { name });
    }

    /// Runs `draw` with its output on an optional-content layer.
    ///
    /// # Errors
    /// Propagates the failure of `draw`.
    pub fn on_layer(
        &mut self,
        layer: ObjectRef<Layer>,
        draw: impl FnOnce(&mut ContentCanvas<'_>) -> WriteResult<()>,
    ) -> WriteResult<()> {
        let properties = MarkedContentProperties::Named(self.resources.name(layer));
        self.enclosed(
            PdfOperatorVariant::BeginMarkedContentWithProps(BeginMarkedContentWithProps::new(
                PdfName::from(b"OC"),
                Some(properties),
            )),
            PdfOperatorVariant::EndMarkedContent,
            draw,
        )
    }

    /// Runs `draw` with its output as content of a structure element, for tagged PDF.
    ///
    /// # Errors
    /// Propagates the failure of `draw`. Fails when `element` is not one of this document, or
    /// the canvas is not that of a page: forms and patterns can be drawn more than once, so
    /// drawing them is tagged instead of their content.
    pub fn tagged(
        &mut self,
        element: StructureElementId,
        draw: impl FnOnce(&mut ContentCanvas<'_>) -> WriteResult<()>,
    ) -> WriteResult<()> {
        let tag = PdfName::from_bytes(
            self.assets
                .structure
                .element(element)?
                .role
                .name(PdfVersion::V1_7)?,
        );
        let marked = self.content.mark()?;
        self.assets
            .structure
            .attach(element, StructureContent::Marked(marked));
        let identifier = ObjectVariant::Integer(i64::from(marked.identifier));
        let properties = Dictionary::from_entries([(b"MCID", identifier)]);
        self.enclosed(
            PdfOperatorVariant::BeginMarkedContentWithProps(BeginMarkedContentWithProps::new(
                tag,
                Some(MarkedContentProperties::Inline(properties)),
            )),
            PdfOperatorVariant::EndMarkedContent,
            draw,
        )
    }

    /// Runs `draw` with its output marked as decoration that is not part of the document's
    /// logical content, such as page numbers and rules.
    ///
    /// # Errors
    /// Propagates the failure of `draw`.
    pub fn artifact(
        &mut self,
        draw: impl FnOnce(&mut ContentCanvas<'_>) -> WriteResult<()>,
    ) -> WriteResult<()> {
        self.enclosed(
            PdfOperatorVariant::BeginMarkedContent {
                tag: PdfName::from(b"Artifact"),
            },
            PdfOperatorVariant::EndMarkedContent,
            draw,
        )
    }

    /// Runs `draw` with its output marked as the page header or footer.
    ///
    /// # Errors
    /// Propagates the failure of `draw`.
    pub(crate) fn page_artifact(
        &mut self,
        kind: PageArtifact,
        draw: impl FnOnce(&mut ContentCanvas<'_>) -> WriteResult<()>,
    ) -> WriteResult<()> {
        let properties = Dictionary::from_entries([
            (
                b"Type".as_slice(),
                ObjectVariant::name_from_bytes(b"Pagination"),
            ),
            (b"Subtype", ObjectVariant::name_from_bytes(kind.pdf_name())),
        ]);
        self.enclosed(
            PdfOperatorVariant::BeginMarkedContentWithProps(BeginMarkedContentWithProps::new(
                PdfName::from(b"Artifact"),
                Some(MarkedContentProperties::Inline(properties)),
            )),
            PdfOperatorVariant::EndMarkedContent,
            draw,
        )
    }

    /// Runs `draw` between `begin` and `end`. The end is written even when `draw` fails, so
    /// that content stays balanced if the caller carries on.
    fn enclosed(
        &mut self,
        begin: PdfOperatorVariant,
        end: PdfOperatorVariant,
        draw: impl FnOnce(&mut ContentCanvas<'_>) -> WriteResult<()>,
    ) -> WriteResult<()> {
        self.content.push(begin);
        let result = draw(self);
        self.content.push(end);
        result
    }

    /// Paints an image or form with its coordinate system mapped through `matrix`.
    fn draw_external_object<T: Resource>(&mut self, object: ObjectRef<T>, matrix: &Transform) {
        let name = self.resources.name(object);
        self.content.push(PdfOperatorVariant::SaveGraphicsState);
        self.transform(matrix);
        self.content
            .push(PdfOperatorVariant::InvokeXObject { name });
        self.content.push(PdfOperatorVariant::RestoreGraphicsState);
    }

    /// Selects the color of fills and text.
    fn set_fill_color(&mut self, color: &ColorSpec) {
        self.content
            .select_color(color, PaintTarget::Fill, self.resources);
    }

    /// Sets the line parameters that differ from the initial ones, which are in effect
    /// because no method leaves others behind.
    fn set_line_style(&mut self, line: &LineStyle) {
        let initial = LineStyle::default();
        if line.width != initial.width {
            self.content
                .push(PdfOperatorVariant::SetLineWidth { width: line.width });
        }
        if line.cap != initial.cap {
            self.content
                .push(PdfOperatorVariant::SetLineCapStyle { style: line.cap });
        }
        if line.join != initial.join {
            self.content
                .push(PdfOperatorVariant::SetLineJoinStyle { style: line.join });
        }
        if line.miter_limit != initial.miter_limit {
            self.content.push(PdfOperatorVariant::SetMiterLimit {
                limit: line.miter_limit,
            });
        }
        if let Some(dash) = &line.dash {
            self.content.push(PdfOperatorVariant::SetDashPattern {
                array: dash.intervals.clone(),
                phase: dash.phase,
            });
        }
    }
}
