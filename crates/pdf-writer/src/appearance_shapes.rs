//! Outlines of annotations, drawn into their appearances.

use std::sync::Arc;

use pdf_annotation_core::{Shape, ShapePaint};
use pdf_graphics::{
    AlphaConstant, DashPattern, LineCap, LineJoin, LineStyle, PathFillType, geometry::Bounds,
    pdf_path::PdfPath, point::Point, polyline::Polyline, rect::Rect, transform::Transform,
};

use crate::{
    content_canvas::ContentCanvas,
    error::WriteResult,
    graphics_state::GraphicsState,
    path_paint::{PathFill, PathPaint, PathStroke},
};

/// Shapes in units of their own, placed on the page.
pub(crate) struct PlacedShapes {
    /// The shapes.
    pub(crate) shapes: Vec<Shape>,
    /// Maps their units to the page.
    pub(crate) placement: Transform,
}

impl PlacedShapes {
    /// The part of the page the shapes and their strokes cover; `None` when there are none.
    pub(crate) fn bounds(&self) -> Option<Rect> {
        self.shapes
            .iter()
            .filter_map(|shape| match shape {
                Shape::Polyline { path, paint } => {
                    let bounds = path.transformed(&self.placement).bounds()?;
                    Some(bounds.inset(-StrokeReach { path, paint }.distance()))
                }
                Shape::Ellipse { bounds, paint } => {
                    let bounds = Polyline::from(bounds)
                        .transformed(&self.placement)
                        .bounds()?;
                    Some(bounds.inset(-paint.width / 2.0))
                }
            })
            .reduce(|covered, bounds| covered.union(&bounds))
    }

    /// Draws the shapes.
    ///
    /// # Errors
    /// Fails when their dashes cannot be drawn or no object numbers are left.
    pub(crate) fn draw(&self, canvas: &mut ContentCanvas<'_>) -> WriteResult<()> {
        canvas.scoped(|canvas| {
            canvas.transform(&self.placement);
            self.shapes.iter().try_for_each(|shape| {
                let brush = match shape {
                    Shape::Polyline { path, paint } => ShapeBrush {
                        path: path.to_pdf_path(),
                        paint,
                    },
                    Shape::Ellipse { bounds, paint } => ShapeBrush {
                        path: PdfPath::ellipse(bounds),
                        paint,
                    },
                };
                brush.draw(canvas)
            })
        })
    }
}

/// How far the stroke of a path reaches beyond its vertices.
struct StrokeReach<'a> {
    /// The path.
    path: &'a Polyline,
    /// The stroke.
    paint: &'a ShapePaint,
}

impl StrokeReach<'_> {
    /// The distance.
    fn distance(&self) -> f32 {
        if self.paint.stroke.is_none() {
            return 0.0;
        }
        let half_width = self.paint.width / 2.0;
        if self.paint.round {
            return half_width;
        }
        half_width * self.sharpest_miter()
    }

    /// The greatest ratio of the length of a mitered corner to the line width.
    fn sharpest_miter(&self) -> f32 {
        let points = self.path.points();
        let closing = if self.path.is_closed() { 2 } else { 0 };
        let vertices: Vec<_> = points.iter().chain(points.iter().take(closing)).collect();
        vertices
            .array_windows()
            .map(|[before, corner, after]| Self::miter(before, corner, after))
            .filter(|miter| *miter <= LineStyle::default().miter_limit)
            .fold(1.0, f32::max)
    }

    /// The ratio of the length of the miter at `corner` to the line width.
    fn miter(before: &Point, corner: &Point, after: &Point) -> f32 {
        let direction = |point: &Point| (point.y - corner.y).atan2(point.x - corner.x);
        let half_angle = (direction(before) - direction(after)) / 2.0;
        half_angle.sin().abs().recip()
    }
}

/// Paints a path as one shape.
struct ShapeBrush<'a> {
    /// The path.
    path: PdfPath,
    /// The paint.
    paint: &'a ShapePaint,
}

impl ShapeBrush<'_> {
    /// Draws the interior, then the outline, each with its own opacity.
    fn draw(&self, canvas: &mut ContentCanvas<'_>) -> WriteResult<()> {
        if let Some(color) = self.paint.fill {
            let fill = PathPaint {
                fill: Some(PathFill {
                    color: color.into(),
                    rule: PathFillType::Winding,
                }),
                stroke: None,
            };
            self.draw_part(&fill, AlphaConstant::from(color.a), canvas)?;
        }
        if let Some(color) = self.paint.stroke {
            let stroke = PathPaint {
                fill: None,
                stroke: Some(PathStroke {
                    color: color.into(),
                    line: self.line_style()?,
                }),
            };
            self.draw_part(&stroke, AlphaConstant::from(color.a), canvas)?;
        }
        Ok(())
    }

    /// Draws the path with `paint` at the opacity `alpha`.
    fn draw_part(
        &self,
        paint: &PathPaint,
        alpha: AlphaConstant,
        canvas: &mut ContentCanvas<'_>,
    ) -> WriteResult<()> {
        if alpha == AlphaConstant::OPAQUE {
            canvas.draw_path(&self.path, paint);
            return Ok(());
        }
        let state = canvas.assets().objects.add(&GraphicsState {
            fill_alpha: alpha,
            stroke_alpha: alpha,
            ..GraphicsState::default()
        })?;
        canvas.scoped(|canvas| {
            canvas.set_graphics_state(state);
            canvas.draw_path(&self.path, paint);
            Ok(())
        })
    }

    /// The parameters of the outline.
    fn line_style(&self) -> WriteResult<LineStyle> {
        let intervals = self.paint.dash.as_deref().unwrap_or_default().to_vec();
        let line = LineStyle {
            width: self.paint.width,
            dash: DashPattern::new(intervals, 0.0)?.map(Arc::new),
            ..LineStyle::default()
        };
        if !self.paint.round {
            return Ok(line);
        }
        Ok(LineStyle {
            cap: LineCap::Round,
            join: LineJoin::Round,
            ..line
        })
    }
}
