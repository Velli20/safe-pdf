//! Dispatch of parsed content-stream operators to their canvas handlers.
use pdf_color_space::color_space::ColorSpace;
use pdf_content_stream_operators::variants::PdfOperatorVariant;
use pdf_graphics::{PaintMode, PathFillType, color::Color, transform::Transform};

use crate::{
    canvas_backend::CanvasBackend, canvas_state::ContentColoring, current_color::PaintTarget,
    error::PdfCanvasError, pdf_canvas::PdfCanvas,
};

impl<B: CanvasBackend> PdfCanvas<'_, B> {
    /// Applies one content-stream operator to the canvas.
    ///
    /// Operators without a visual effect on this canvas (compatibility sections, Type 3 glyph
    /// metrics, rendering intent and flatness) are accepted and ignored. Color operators are
    /// ignored while the current content is uncolored.
    pub(crate) fn apply_operator(&mut self, op: &PdfOperatorVariant) -> Result<(), PdfCanvasError> {
        match op {
            PdfOperatorVariant::LineTo { x, y } => {
                self.current_path.line_to(*x, *y);
                Ok(())
            }
            PdfOperatorVariant::MoveTo { x, y } => {
                self.current_path.move_to(*x, *y);
                Ok(())
            }
            PdfOperatorVariant::CurveTo {
                x1,
                y1,
                x2,
                y2,
                x3,
                y3,
            } => {
                self.current_path.curve_to(*x1, *y1, *x2, *y2, *x3, *y3);
                Ok(())
            }
            PdfOperatorVariant::CurveToV { x2, y2, x3, y3 } => {
                // `v` uses the current point as its first control point.
                let (x1, y1) = self
                    .current_path
                    .current_point()
                    .ok_or(PdfCanvasError::CurrentPointRequired)?;
                self.current_path.curve_to(x1, y1, *x2, *y2, *x3, *y3);
                Ok(())
            }
            PdfOperatorVariant::CurveToY { x1, y1, x3, y3 } => {
                // `y` uses its end point as its second control point.
                self.current_path.curve_to(*x1, *y1, *x3, *y3, *x3, *y3);
                Ok(())
            }
            PdfOperatorVariant::ClosePath => {
                self.current_path.close();
                Ok(())
            }
            PdfOperatorVariant::Rectangle {
                x,
                y,
                width,
                height,
            } => {
                self.current_path.rect(*x, *y, *width, *height);
                Ok(())
            }
            PdfOperatorVariant::StrokePath => {
                self.end_path(Some((PaintMode::Stroke, PathFillType::default())))
            }
            PdfOperatorVariant::CloseStrokePath => {
                self.current_path.close();
                self.end_path(Some((PaintMode::Stroke, PathFillType::default())))
            }
            PdfOperatorVariant::FillPathNonZero => {
                self.end_path(Some((PaintMode::Fill, PathFillType::Winding)))
            }
            PdfOperatorVariant::FillPathEvenOdd => {
                self.end_path(Some((PaintMode::Fill, PathFillType::EvenOdd)))
            }
            PdfOperatorVariant::FillAndStrokePathNonZero => {
                self.end_path(Some((PaintMode::FillAndStroke, PathFillType::Winding)))
            }
            PdfOperatorVariant::FillAndStrokePathEvenOdd => {
                self.end_path(Some((PaintMode::FillAndStroke, PathFillType::EvenOdd)))
            }
            PdfOperatorVariant::CloseFillAndStrokePathNonZero => {
                self.current_path.close();
                self.end_path(Some((PaintMode::FillAndStroke, PathFillType::Winding)))
            }
            PdfOperatorVariant::CloseFillAndStrokePathEvenOdd => {
                self.current_path.close();
                self.end_path(Some((PaintMode::FillAndStroke, PathFillType::EvenOdd)))
            }
            PdfOperatorVariant::EndPath => self.end_path(None),
            PdfOperatorVariant::ClipNonZero => {
                self.pending_clip = Some(PathFillType::Winding);
                Ok(())
            }
            PdfOperatorVariant::ClipEvenOdd => {
                self.pending_clip = Some(PathFillType::EvenOdd);
                Ok(())
            }
            PdfOperatorVariant::SetGrayFill { .. }
            | PdfOperatorVariant::SetGrayStroke { .. }
            | PdfOperatorVariant::SetRGBFill { .. }
            | PdfOperatorVariant::SetRGBStroke { .. }
            | PdfOperatorVariant::SetCMYKFill { .. }
            | PdfOperatorVariant::SetCMYKStroke { .. }
            | PdfOperatorVariant::SetStrokeColorSpace { .. }
            | PdfOperatorVariant::SetNonStrokingColorSpace { .. }
            | PdfOperatorVariant::SetStrokingColor(_)
            | PdfOperatorVariant::SetNonStrokingColor(_) => self.apply_color_operator(op),
            PdfOperatorVariant::SetLineWidth { width } => {
                self.state.paint.line.width = *width;
                Ok(())
            }
            PdfOperatorVariant::SetLineCapStyle { style } => {
                self.state.paint.line.cap = *style;
                Ok(())
            }
            PdfOperatorVariant::SetLineJoinStyle { style } => {
                self.state.paint.line.join = *style;
                Ok(())
            }
            PdfOperatorVariant::SetMiterLimit { limit } => {
                self.state.paint.line.miter_limit = *limit;
                Ok(())
            }
            PdfOperatorVariant::SetDashPattern { array, phase } => {
                self.set_dash_pattern(array, *phase)
            }
            PdfOperatorVariant::SetGraphicsStateFromDict { dict_name } => {
                self.set_graphics_state_from_dict(dict_name)
            }
            PdfOperatorVariant::SaveGraphicsState => self.save(),
            PdfOperatorVariant::RestoreGraphicsState => self.restore(),
            PdfOperatorVariant::ConcatMatrix { matrix } => {
                // `cm` post-multiplies the CTM: CTM_new = CTM_old × M.
                self.state.concat_transform(matrix);
                Ok(())
            }
            PdfOperatorVariant::BeginMarkedContent { tag } => {
                if let Some(filter) = &mut self.optional_content {
                    filter.begin(tag, || None);
                }
                Ok(())
            }
            PdfOperatorVariant::BeginMarkedContentWithProps(op) => {
                self.begin_marked_content_with_properties(op.tag(), op.properties())
            }
            PdfOperatorVariant::EndMarkedContent => {
                if let Some(filter) = &mut self.optional_content {
                    filter.end();
                }
                Ok(())
            }
            PdfOperatorVariant::BeginText => {
                self.state
                    .text_state
                    .position
                    .set_matrices(Transform::identity());
                // Clear any stale clip accumulator (guards against a missing ET from a prior object).
                self.pending_text_clip = None;
                Ok(())
            }
            PdfOperatorVariant::EndText => self.end_text_object(),
            PdfOperatorVariant::MoveTextPosition { tx, ty } => {
                self.state.text_state.position.move_line_position(*tx, *ty);
                Ok(())
            }
            PdfOperatorVariant::MoveTextPositionAndSetLeading { tx, ty } => {
                // `TD` sets the leading to `-ty`, then acts as `Td`.
                let text_state = &mut self.state.text_state;
                text_state.position.leading = -*ty;
                text_state.position.move_line_position(*tx, *ty);
                Ok(())
            }
            PdfOperatorVariant::SetTextMatrix { matrix } => {
                self.state.text_state.position.set_matrices(*matrix);
                Ok(())
            }
            PdfOperatorVariant::MoveToNextLine => self.move_to_start_of_next_line(),
            PdfOperatorVariant::ShowText { text } => {
                self.render_text_items(std::slice::from_ref(text))
            }
            PdfOperatorVariant::MoveNextLineShowText { text } => {
                self.move_to_start_of_next_line()?;
                self.render_text_items(std::slice::from_ref(text))
            }
            PdfOperatorVariant::SetSpacingMoveShowText {
                word_spacing,
                char_spacing,
                text,
            } => {
                self.set_word_spacing(*word_spacing)?;
                self.set_character_spacing(*char_spacing)?;
                self.move_to_start_of_next_line()?;
                self.render_text_items(std::slice::from_ref(text))
            }
            PdfOperatorVariant::ShowTextArray { elements } => self.render_text_items(elements),
            PdfOperatorVariant::SetCharacterSpacing { spacing } => {
                self.set_character_spacing(*spacing)
            }
            PdfOperatorVariant::SetWordSpacing { spacing } => self.set_word_spacing(*spacing),
            PdfOperatorVariant::SetHorizontalScaling { scale } => {
                // `Tz` gives the scaling as a percentage.
                self.state.text_state.style.horizontal_scale = *scale / 100.0;
                Ok(())
            }
            PdfOperatorVariant::SetLeading { leading } => {
                self.state.text_state.position.leading = *leading;
                Ok(())
            }
            PdfOperatorVariant::SetFont { name, size } => self.set_font_and_size(name, *size),
            PdfOperatorVariant::SetRenderingMode { mode } => {
                self.state.paint.rendering_mode = *mode;
                Ok(())
            }
            PdfOperatorVariant::SetTextRise { rise } => {
                self.state.text_state.style.rise = *rise;
                Ok(())
            }
            PdfOperatorVariant::InvokeXObject { name } => self.invoke_xobject(name),
            PdfOperatorVariant::InlineImage(image) => self.paint_inline_image(image),
            PdfOperatorVariant::PaintShading { name } => self.paint_shading(name),
            PdfOperatorVariant::BeginCompatibility
            | PdfOperatorVariant::EndCompatibility
            | PdfOperatorVariant::SetCharWidthAndBoundingBox { .. }
            | PdfOperatorVariant::SetCharWidth { .. }
            | PdfOperatorVariant::SetRenderingIntent { .. }
            | PdfOperatorVariant::SetFlatnessTolerance { .. } => Ok(()),
        }
    }

    /// Applies a color or color-space operator, unless the current content is uncolored.
    ///
    /// Uncolored content is painted in a color chosen outside of it, so its own color
    /// operators are ignored. Operators that do not set a color are ignored here too.
    fn apply_color_operator(&mut self, op: &PdfOperatorVariant) -> Result<(), PdfCanvasError> {
        if self.state.coloring == ContentColoring::Uncolored {
            return Ok(());
        }
        match op {
            PdfOperatorVariant::SetGrayFill { gray } => self.set_device_color(
                PaintTarget::Fill,
                ColorSpace::DeviceGray,
                Color::from_gray(*gray),
            ),
            PdfOperatorVariant::SetGrayStroke { gray } => self.set_device_color(
                PaintTarget::Stroke,
                ColorSpace::DeviceGray,
                Color::from_gray(*gray),
            ),
            PdfOperatorVariant::SetRGBFill { r, g, b } => self.set_device_color(
                PaintTarget::Fill,
                ColorSpace::DeviceRGB,
                Color::from_rgb(*r, *g, *b),
            ),
            PdfOperatorVariant::SetRGBStroke { r, g, b } => self.set_device_color(
                PaintTarget::Stroke,
                ColorSpace::DeviceRGB,
                Color::from_rgb(*r, *g, *b),
            ),
            PdfOperatorVariant::SetCMYKFill { c, m, y, k } => self.set_device_color(
                PaintTarget::Fill,
                ColorSpace::DeviceCMYK,
                Color::from_cmyk(*c, *m, *y, *k),
            ),
            PdfOperatorVariant::SetCMYKStroke { c, m, y, k } => self.set_device_color(
                PaintTarget::Stroke,
                ColorSpace::DeviceCMYK,
                Color::from_cmyk(*c, *m, *y, *k),
            ),
            PdfOperatorVariant::SetStrokeColorSpace { name } => {
                self.set_color_space(PaintTarget::Stroke, name)
            }
            PdfOperatorVariant::SetNonStrokingColorSpace { name } => {
                self.set_color_space(PaintTarget::Fill, name)
            }
            PdfOperatorVariant::SetStrokingColor(color) => match &color.pattern {
                Some(pattern) => {
                    self.set_pattern_color(PaintTarget::Stroke, &color.components, pattern)
                }
                None => self.set_color(PaintTarget::Stroke, &color.components),
            },
            PdfOperatorVariant::SetNonStrokingColor(color) => match &color.pattern {
                Some(pattern) => {
                    self.set_pattern_color(PaintTarget::Fill, &color.components, pattern)
                }
                None => self.set_color(PaintTarget::Fill, &color.components),
            },
            _ => Ok(()),
        }
    }
}
