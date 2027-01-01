//! Paths without what areas cover.

use pdf_content_stream_operators::{
    path_operators::PathPainting, variants::PdfOperatorVariant as Operator,
};
use pdf_graphics::{
    ConvexArea, PathFillType, pdf_path::PdfPath, point::Point, polyline::Polyline,
    transform::Transform,
};

/// A path that is painted, clips or both.
pub(crate) struct PaintedPath<'a> {
    /// The path in user space.
    pub(crate) path: &'a PdfPath,
    /// Maps user space to page space.
    pub(crate) transform: Transform,
    /// How it is painted, unless it is not.
    pub(crate) painting: Option<PathPainting>,
    /// The operator that makes it the clip, if there is one.
    pub(crate) clip: Option<Operator>,
    /// How far lines reach from the path, on the page.
    pub(crate) line_reach: f32,
}

impl PaintedPath<'_> {
    /// The operators that draw it without what is in `areas`; `None` when nothing is.
    ///
    /// Curves become lines, and what is filled, stroked and clipped are paths of their own.
    pub(crate) fn cut(&self, areas: &[ConvexArea]) -> Option<Vec<Operator>> {
        let subpaths = self.path.flattened(&self.transform);
        let is_touched = areas.iter().any(|area| self.touches(&subpaths, area));
        if !is_touched {
            return None;
        }
        let Ok(to_user) = self.transform.try_inverse() else {
            // It paints nothing.
            return Some(self.clip_to_nothing());
        };
        let mut operators = Vec::new();
        let outlines = cut_outlines(&subpaths, areas);
        if let Some(painting) = self.painting
            && painting.mode.fills()
            && !outlines.is_empty()
        {
            append(&mut operators, &outlines, true, &to_user);
            operators.push(match painting.fill_rule {
                PathFillType::EvenOdd => Operator::FillPathEvenOdd,
                PathFillType::Winding => Operator::FillPathNonZero,
            });
        }
        if self.is_stroked() {
            let lines = self.cut_lines(&subpaths, areas);
            if !lines.is_empty() {
                append(&mut operators, &lines, false, &to_user);
                operators.push(Operator::StrokePath);
            }
        }
        if let Some(clip) = &self.clip {
            if outlines.is_empty() {
                operators.extend(self.clip_to_nothing());
            } else {
                append(&mut operators, &outlines, true, &to_user);
                operators.extend([clip.clone(), Operator::EndPath]);
            }
        }
        Some(operators)
    }

    /// Whether some of what `subpaths` fill or stroke is in `area`.
    fn touches(&self, subpaths: &[Polyline], area: &ConvexArea) -> bool {
        subpaths.iter().any(|subpath| {
            area.overlaps(&subpath.points)
                || subpath
                    .segments()
                    .any(|line| area.cut_out_of_line(line, self.reach()) != [line])
        })
    }

    /// Whether lines are drawn along it.
    fn is_stroked(&self) -> bool {
        self.painting
            .is_some_and(|painting| painting.mode.strokes())
    }

    /// How far from the path something is drawn.
    fn reach(&self) -> f32 {
        if self.is_stroked() {
            self.line_reach
        } else {
            0.0
        }
    }

    /// The lines of `subpaths` that stay clear of `areas`.
    fn cut_lines(&self, subpaths: &[Polyline], areas: &[ConvexArea]) -> Vec<Vec<Point>> {
        let mut lines: Vec<Vec<Point>> = Vec::new();
        for subpath in subpaths {
            let mut end = None;
            for line in subpath.segments() {
                let parts = areas.iter().fold(vec![line], |parts, area| {
                    let cut = |line| area.cut_out_of_line(line, self.reach());
                    parts.into_iter().flat_map(cut).collect()
                });
                for part in parts {
                    match lines.last_mut().filter(|_| end == Some(part.start)) {
                        Some(line) => line.push(part.end),
                        None => lines.push(vec![part.start, part.end]),
                    }
                    end = Some(part.end);
                }
            }
        }
        lines
    }

    /// The operators that make an empty path the clip, if this one was.
    fn clip_to_nothing(&self) -> Vec<Operator> {
        let Some(clip) = &self.clip else {
            return Vec::new();
        };
        let nothing = Operator::Rectangle {
            x: 0.0,
            y: 0.0,
            width: 0.0,
            height: 0.0,
        };
        vec![nothing, clip.clone(), Operator::EndPath]
    }
}

/// The parts of the areas within `subpaths` that are outside of `areas`.
fn cut_outlines(subpaths: &[Polyline], areas: &[ConvexArea]) -> Vec<Vec<Point>> {
    let outlines = subpaths.iter().map(|subpath| subpath.points.clone());
    areas.iter().fold(outlines.collect(), |outlines, area| {
        let cut = |outline: Vec<Point>| area.cut_out_of(&outline);
        outlines.into_iter().flat_map(cut).collect()
    })
}

/// Appends operators that construct `lines`, which `to_user` maps to user space.
fn append(
    operators: &mut Vec<Operator>,
    lines: &[Vec<Point>],
    is_closed: bool,
    to_user: &Transform,
) {
    for line in lines {
        let path = Polyline::new(line.clone(), is_closed).transformed(to_user);
        Operator::append_path(&path.to_pdf_path(), operators);
    }
}
