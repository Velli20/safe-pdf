//! Convex areas, for telling what is inside them and cutting them out of outlines.

use crate::{
    BoundsAccumulator, geometry::Bounds, point::Point, polyline::Polyline, quad::Quad, rect::Rect,
};

/// The least extent at which an overlap counts as one. Shapes that only share an edge do not
/// overlap.
const LEAST_OVERLAP: f32 = 1e-3;

/// A straight edge that an area is on one side of.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Edge {
    /// The unit vector that points into the area.
    inward: Point,
    /// How far along that vector the edge is.
    offset: f32,
}

impl Edge {
    /// The edge through `start` and `end` of an area that turns counterclockwise; `None` when they
    /// are the same.
    fn through(start: Point, end: Point) -> Option<Self> {
        let (x, y) = (end.x - start.x, end.y - start.y);
        let length = x.hypot(y);
        if !length.is_finite() || length <= f32::EPSILON {
            return None;
        }
        let inward = Point::new(-y / length, x / length);
        Some(Self {
            inward,
            offset: inward.x * start.x + inward.y * start.y,
        })
    }

    /// How far inside of the edge `point` is.
    fn depth(&self, point: Point) -> f32 {
        self.inward.x * point.x + self.inward.y * point.y - self.offset
    }

    /// The same edge seen from the other side.
    fn reversed(&self) -> Self {
        Self {
            inward: Point::new(-self.inward.x, -self.inward.y),
            offset: -self.offset,
        }
    }

    /// The part of the closed outline `points` on the inside.
    fn clip(&self, points: &[Point]) -> Vec<Point> {
        let mut clipped = Vec::with_capacity(points.len().saturating_add(1));
        let Some(mut previous) = points.last().copied() else {
            return clipped;
        };
        for point in points.iter().copied() {
            let (before, after) = (self.depth(previous), self.depth(point));
            if (before < 0.0) != (after < 0.0) {
                clipped.push(previous.lerp(point, before / (before - after)));
            }
            if after >= 0.0 {
                clipped.push(point);
            }
            previous = point;
        }
        clipped
    }
}

/// A straight line between two points.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Segment {
    /// Where it starts.
    pub start: Point,
    /// Where it ends.
    pub end: Point,
}

impl Polyline {
    /// The lines between the vertices, with the one that closes it.
    pub fn segments(&self) -> impl Iterator<Item = Segment> + '_ {
        let closing = self.points.first().filter(|_| self.closed);
        let ends = self.points.iter().skip(1).chain(closing);
        self.points.iter().zip(ends).map(|(start, end)| Segment {
            start: *start,
            end: *end,
        })
    }
}

/// A convex area that is not empty.
#[derive(Debug, Clone, PartialEq)]
pub struct ConvexArea {
    /// The edges, in the order they are around the area.
    edges: Vec<Edge>,
    /// The corners, counterclockwise when y grows upwards.
    corners: Vec<Point>,
}

impl ConvexArea {
    /// The inside of `quad`; `None` when it is empty, not finite or not convex.
    #[must_use]
    pub fn new(quad: &Quad) -> Option<Self> {
        if !quad.is_finite() || !quad.is_convex() {
            return None;
        }
        let mut corners = quad.corners.to_vec();
        if signed_area(&corners) < 0.0 {
            corners.reverse();
        }
        let ends = corners.iter().cycle().skip(1);
        let edges = corners
            .iter()
            .zip(ends)
            .map(|(start, end)| Edge::through(*start, *end))
            .collect::<Option<Vec<_>>>()?;
        Some(Self { edges, corners })
    }

    /// The corners in the order they are around the area.
    #[must_use]
    pub fn corners(&self) -> &[Point] {
        &self.corners
    }

    /// The part of the closed outline `points` within the area; empty when there is none.
    #[must_use]
    pub fn clip(&self, points: &[Point]) -> Vec<Point> {
        self.edges
            .iter()
            .fold(points.to_vec(), |points, edge| edge.clip(&points))
    }

    /// Whether some of the inside of the closed outline `points` is within the area. An outline
    /// that only touches it from outside is not.
    #[must_use]
    pub fn overlaps(&self, points: &[Point]) -> bool {
        let clipped = self.clip(points);
        let bounds: Option<Rect> = clipped.into_iter().collect::<BoundsAccumulator>().finish();
        bounds
            .is_some_and(|bounds| bounds.width() > LEAST_OVERLAP && bounds.height() > LEAST_OVERLAP)
    }

    /// Whether all `points` are within the area.
    #[must_use]
    pub fn contains_all(&self, points: &[Point]) -> bool {
        points.iter().all(|point| {
            let mut edges = self.edges.iter();
            edges.all(|edge| edge.depth(*point) >= -LEAST_OVERLAP)
        })
    }

    /// The parts of the closed outline `points` outside of the area.
    ///
    /// The outside is divided into parts that do not overlap, and each of the results is the
    /// outline within one of them. Filling the results of all outlines of a path together, by
    /// either rule, fills what the path did without the area.
    #[must_use]
    pub fn cut_out_of(&self, points: &[Point]) -> Vec<Vec<Point>> {
        let mut rest = points.to_vec();
        let mut outside = Vec::new();
        for edge in &self.edges {
            let part = edge.reversed().clip(&rest);
            if part.len() > 2 {
                outside.push(part);
            }
            rest = edge.clip(&rest);
        }
        outside
    }

    /// The parts of `line` that are at least `distance` away from every edge of the area.
    #[must_use]
    pub fn cut_out_of_line(&self, line: Segment, distance: f32) -> Vec<Segment> {
        // The fractions of the line between which it is within the widened area.
        let (mut first, mut last) = (0.0_f32, 1.0_f32);
        for edge in &self.edges {
            let start = edge.depth(line.start) + distance;
            let end = edge.depth(line.end) + distance;
            if start < 0.0 && end < 0.0 {
                return vec![line];
            }
            let crossing = start / (start - end);
            if start < 0.0 {
                first = first.max(crossing);
            } else if end < 0.0 {
                last = last.min(crossing);
            }
        }
        if first >= last {
            return vec![line];
        }
        let mut outside = Vec::new();
        if first > 0.0 {
            outside.push(Segment {
                start: line.start,
                end: line.start.lerp(line.end, first),
            });
        }
        if last < 1.0 {
            outside.push(Segment {
                start: line.start.lerp(line.end, last),
                end: line.end,
            });
        }
        outside
    }
}

impl Bounds for ConvexArea {
    fn bounds(&self) -> Option<Rect> {
        let corners = self.corners.iter().copied();
        corners.collect::<BoundsAccumulator>().finish()
    }
}

/// Twice the area within `corners`, negative when they turn clockwise.
fn signed_area(corners: &[Point]) -> f32 {
    // Relative to a corner, so that positions far from the origin do not round it away.
    let Some(origin) = corners.first() else {
        return 0.0;
    };
    let ends = corners.iter().cycle().skip(1);
    let cross = |(start, end): (&Point, &Point)| {
        (start.x - origin.x) * (end.y - origin.y) - (end.x - origin.x) * (start.y - origin.y)
    };
    corners.iter().zip(ends).map(cross).sum()
}
