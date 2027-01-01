//! Paths as straight lines.

use crate::{
    bezier::{elevate_quadratic, evaluate_cubic_bezier},
    pdf_path::{PathVerb, PdfPath},
    point::Point,
    polyline::Polyline,
    transform::Transform,
};

/// The number of lines that stand for a curve.
const CURVE_LINES: u8 = 24;

impl PdfPath {
    /// The subpaths in the space that `transform` maps to, with curves divided into lines.
    #[must_use]
    pub fn flattened(&self, transform: &Transform) -> Vec<Polyline> {
        let mut flattening = Flattening {
            transform,
            subpaths: Vec::new(),
            current: Polyline::default(),
        };
        for verb in &self.verbs {
            flattening.add(verb);
        }
        flattening.finish_subpath();
        flattening.subpaths
    }
}

/// Collects the subpaths of a path.
struct Flattening<'a> {
    /// Maps the path to the space of the result.
    transform: &'a Transform,
    /// The finished subpaths.
    subpaths: Vec<Polyline>,
    /// The subpath being collected.
    current: Polyline,
}

impl Flattening<'_> {
    /// Adds what `verb` draws.
    fn add(&mut self, verb: &PathVerb) {
        match *verb {
            PathVerb::MoveTo { x, y } => {
                self.finish_subpath();
                self.add_point(x, y);
            }
            PathVerb::LineTo { x, y } => self.add_point(x, y),
            PathVerb::CubicTo {
                x1,
                y1,
                x2,
                y2,
                x3,
                y3,
            } => {
                let points = [(x1, y1), (x2, y2), (x3, y3)];
                self.add_curve(points.map(|(x, y)| self.mapped(x, y)));
            }
            PathVerb::QuadTo { x1, y1, x2, y2 } => {
                let (control, end) = (self.mapped(x1, y1), self.mapped(x2, y2));
                let start = self.current.points.last().copied().unwrap_or(control);
                let [first, second] = elevate_quadratic(start, control, end);
                self.add_curve([first, second, end]);
            }
            PathVerb::Close => self.close(),
        }
    }

    /// The point (`x`, `y`) of the path in the space of the result.
    fn mapped(&self, x: f32, y: f32) -> Point {
        self.transform.map_point(Point::new(x, y))
    }

    /// Adds a line to (`x`, `y`).
    fn add_point(&mut self, x: f32, y: f32) {
        let point = self.mapped(x, y);
        self.current.points.push(point);
    }

    /// Adds a curve with these control points and end.
    fn add_curve(&mut self, [first, second, end]: [Point; 3]) {
        let start = self.current.points.last().copied().unwrap_or(first);
        let curve = [start, first, second, end];
        let points = (1..CURVE_LINES).map(|step| {
            let fraction = f32::from(step) / f32::from(CURVE_LINES);
            evaluate_cubic_bezier(curve, fraction)
        });
        self.current.points.extend(points);
        self.current.points.push(end);
    }

    /// Closes the subpath. The next one starts where it did, unless it is moved.
    fn close(&mut self) {
        let start = self.current.points.first().copied();
        self.current.close();
        self.finish_subpath();
        self.current.points.extend(start);
    }

    /// Ends the subpath. One that only has a start draws nothing.
    fn finish_subpath(&mut self) {
        let subpath = std::mem::take(&mut self.current);
        if subpath.points.len() > 1 || subpath.closed {
            self.subpaths.push(subpath);
        }
    }
}
