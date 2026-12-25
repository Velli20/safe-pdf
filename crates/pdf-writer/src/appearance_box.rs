//! Backgrounds and borders of generated appearances.

use std::sync::Arc;

use pdf_annotation_core::style::ResolvedStyle;
use pdf_graphics::{DashPattern, LineStyle, PathFillType, pdf_path::PdfPath, rect::Rect};

use crate::{
    content_canvas::ContentCanvas,
    error::WriteResult,
    path_paint::{PathFill, PathPaint, PathStroke},
};

/// The space between a border and the text in it.
const TEXT_PADDING: f32 = 2.0;

/// An area with the background and border of a style.
pub(crate) struct AppearanceBox<'a> {
    /// The outer edges.
    pub(crate) bounds: Rect,
    /// The style.
    pub(crate) style: &'a ResolvedStyle,
}

impl AppearanceBox<'_> {
    /// The width of the border, or zero when there is none.
    fn border_width(&self) -> f32 {
        match self.style.border_color {
            Some(_) => self.style.border_width,
            None => 0.0,
        }
    }

    /// The area inside the border.
    pub(crate) fn inside(&self) -> Rect {
        self.bounds.inset(self.border_width())
    }

    /// The area for text.
    pub(crate) fn content_bounds(&self) -> Rect {
        self.inside().inset(TEXT_PADDING)
    }

    /// Draws a rectangular box.
    ///
    /// # Errors
    /// Fails when the dashes of the border cannot be drawn.
    pub(crate) fn draw(&self, canvas: &mut ContentCanvas<'_>) -> WriteResult<()> {
        canvas.draw_path(&PdfPath::from(&self.outline()), &self.paint()?);
        Ok(())
    }

    /// Draws a round box, for radio buttons.
    ///
    /// # Errors
    /// Fails when the dashes of the border cannot be drawn.
    pub(crate) fn draw_round(&self, canvas: &mut ContentCanvas<'_>) -> WriteResult<()> {
        canvas.draw_path(&PdfPath::ellipse(&self.outline()), &self.paint()?);
        Ok(())
    }

    /// Draws what is in the box, without what would reach over its border.
    ///
    /// # Errors
    /// Propagates the failure of `draw`.
    pub(crate) fn draw_inside(
        &self,
        canvas: &mut ContentCanvas<'_>,
        draw: impl FnOnce(&mut ContentCanvas<'_>) -> WriteResult<()>,
    ) -> WriteResult<()> {
        canvas.scoped(|canvas| {
            canvas.clip(&PdfPath::from(&self.inside()), PathFillType::Winding);
            draw(canvas)
        })
    }

    /// The path the border is centered on.
    fn outline(&self) -> Rect {
        self.bounds.inset(self.border_width() / 2.0)
    }

    /// The paint of the background and border.
    fn paint(&self) -> WriteResult<PathPaint> {
        let fill = self.style.background.map(|color| PathFill {
            color: color.into(),
            rule: PathFillType::Winding,
        });
        let Some(color) = self
            .style
            .border_color
            .filter(|_| self.border_width() > 0.0)
        else {
            return Ok(PathPaint { fill, stroke: None });
        };
        let intervals = self.style.dash.clone().unwrap_or_default();
        let line = LineStyle {
            width: self.border_width(),
            dash: DashPattern::new(intervals, 0.0)?.map(Arc::new),
            ..LineStyle::default()
        };
        let stroke = Some(PathStroke {
            color: color.into(),
            line,
        });
        Ok(PathPaint { fill, stroke })
    }
}
