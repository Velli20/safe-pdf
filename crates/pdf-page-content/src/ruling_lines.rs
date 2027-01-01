//! Straight lines that a page draws along and across its text.

use pdf_graphics::{
    Bounds, LineFrame,
    pdf_path::{PathVerb, PdfPath},
    point::Point,
    rect::Rect,
    transform::Transform,
};

use crate::{
    page_content::PageContent,
    page_object::{PageObject, PageObjectKind},
};

/// How far the ends of a line can be off its direction, in points.
const LARGEST_SLANT: f32 = 0.5;
/// The shortest line that can be part of a border, in points.
const SHORTEST_LINE: f32 = 4.0;
/// The thickest filled area that is a line, in points.
const THICKEST_LINE: f32 = 3.0;

/// A straight line along the rows of text, or across them.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct RulingLine {
    /// Where it is in the direction it does not run in.
    pub(crate) place: f32,
    /// Where it starts.
    pub(crate) start: f32,
    /// Where it ends, which is after the start.
    pub(crate) end: f32,
}

/// The straight lines of a page, in the frame of its text.
#[derive(Debug, Clone, Default)]
pub(crate) struct RulingLines {
    /// Those along the rows.
    pub(crate) along: Vec<RulingLine>,
    /// Those across the rows.
    pub(crate) across: Vec<RulingLine>,
}

impl RulingLine {
    /// The line at `place` between two ends, which come in either order.
    fn new(place: f32, end: f32, other_end: f32) -> Self {
        Self {
            place,
            start: end.min(other_end),
            end: end.max(other_end),
        }
    }

    /// Whether it passes `place`, or ends at most `tolerance` before it.
    pub(crate) fn reaches(&self, place: f32, tolerance: f32) -> bool {
        (self.start - tolerance..=self.end + tolerance).contains(&place)
    }
}

impl RulingLines {
    /// Finds the lines that `content` draws, as seen in `frame`. Borders are drawn as strokes or as
    /// thin filled rectangles.
    pub(crate) fn read(content: &PageContent, frame: &LineFrame) -> Self {
        let mut lines = Self::default();
        for object in &content.objects {
            let PageObjectKind::Path(painted) = &object.kind else {
                continue;
            };
            if object.bounds.is_none() {
                continue;
            }
            let to_frame = frame.transform().post_concatenated(&object.transform);
            for subpath in Subpath::read(&content.path_of(object), &to_frame) {
                if painted.paint_mode.strokes() {
                    lines.add_outline(&subpath);
                } else {
                    lines.add_area(&subpath);
                }
            }
        }
        lines
    }

    /// How many there are.
    pub(crate) fn len(&self) -> usize {
        self.along.len().saturating_add(self.across.len())
    }

    /// Adds the straight parts of a stroked path.
    fn add_outline(&mut self, subpath: &Subpath) {
        for [start, end] in subpath.points.array_windows() {
            let (width, height) = ((end.x - start.x).abs(), (end.y - start.y).abs());
            if height <= LARGEST_SLANT && width >= SHORTEST_LINE {
                self.along.push(RulingLine::new(start.y, start.x, end.x));
            } else if width <= LARGEST_SLANT && height >= SHORTEST_LINE {
                self.across.push(RulingLine::new(start.x, start.y, end.y));
            }
        }
    }

    /// Adds a filled path that is so thin that it looks like a line.
    fn add_area(&mut self, subpath: &Subpath) {
        let corners = subpath.points.iter().map(|point| Rect {
            left: point.x,
            top: point.y,
            right: point.x,
            bottom: point.y,
        });
        let Some(area) = corners.reduce(|area, corner| area.union(&corner)) else {
            return;
        };
        let (width, height) = (area.width(), area.height());
        if height <= THICKEST_LINE && width >= SHORTEST_LINE {
            let middle = f32::midpoint(area.top, area.bottom);
            self.along
                .push(RulingLine::new(middle, area.left, area.right));
        } else if width <= THICKEST_LINE && height >= SHORTEST_LINE {
            let middle = f32::midpoint(area.left, area.right);
            self.across
                .push(RulingLine::new(middle, area.top, area.bottom));
        }
    }
}

impl PageContent {
    /// The path that `object` paints, in the user space it is painted in.
    fn path_of(&self, object: &PageObject) -> PdfPath {
        let mut path = PdfPath::default();
        let operators = self.stream.operators.get(object.operators.clone());
        for operator in operators.unwrap_or_default() {
            operator.extend_path(&mut path);
        }
        path
    }
}

/// The corners of a part of a path that is drawn without lifting the pen.
#[derive(Default)]
struct Subpath {
    /// The corners, which start again with the first one when it is closed.
    points: Vec<Point>,
}

impl Subpath {
    /// Divides `path`, mapped by `transform`. Parts with curves are left out, as borders with round
    /// corners still have their straight sides.
    fn read(path: &PdfPath, transform: &Transform) -> Vec<Self> {
        let mut subpaths = vec![Self::default()];
        let mut start = |points: Vec<Point>| subpaths.push(Self { points });
        let mut points: Vec<Point> = Vec::new();
        for verb in &path.verbs {
            match *verb {
                PathVerb::MoveTo { x, y } => {
                    start(std::mem::take(&mut points));
                    points.push(transform.map_point(Point::new(x, y)));
                }
                PathVerb::LineTo { x, y } => points.push(transform.map_point(Point::new(x, y))),
                PathVerb::CubicTo { x3: x, y3: y, .. } | PathVerb::QuadTo { x2: x, y2: y, .. } => {
                    start(std::mem::take(&mut points));
                    points.push(transform.map_point(Point::new(x, y)));
                }
                PathVerb::Close => points.extend(points.first().copied()),
            }
        }
        start(points);
        subpaths.retain(|subpath| {
            let mut points = subpath.points.iter();
            points.len() > 1 && points.all(|point| point.x.is_finite() && point.y.is_finite())
        });
        subpaths
    }
}

impl Bounds for RulingLines {
    /// The extent in the frame.
    fn bounds(&self) -> Option<Rect> {
        let along = self.along.iter().map(|line| Rect {
            left: line.start,
            top: line.place,
            right: line.end,
            bottom: line.place,
        });
        let across = self.across.iter().map(|line| Rect {
            left: line.place,
            top: line.start,
            right: line.place,
            bottom: line.end,
        });
        along.chain(across).reduce(|all, line| all.union(&line))
    }
}
