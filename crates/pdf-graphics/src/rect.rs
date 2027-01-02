use crate::{geometry::Translate, point::Point, size::Size, transform::Transform};

/// An axis-aligned rectangle whose edge coordinate type defaults to `f32`.
#[derive(Debug, Default, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(
    feature = "typescript",
    ts(export_to = "annotation_contract.ts", concrete(T = f32))
)]
pub struct Rect<T = f32> {
    /// The left edge of the rectangle.
    pub left: T,
    /// The top edge of the rectangle.
    pub top: T,
    /// The right edge of the rectangle.
    pub right: T,
    /// The bottom edge of the rectangle.
    pub bottom: T,
}

impl Translate for Rect<f32> {
    /// Moves all edges without normalizing or validating.
    fn translate(&mut self, delta: Point) {
        self.left += delta.x;
        self.right += delta.x;
        self.top += delta.y;
        self.bottom += delta.y;
    }
}

impl Rect<f32> {
    pub const UNIT_RECT: Rect = Rect {
        left: 0.0,
        top: 0.0,
        right: 1.0,
        bottom: 1.0,
    };

    /// Creates a new rectangle with the given width and height, with the top-left corner at (0, 0).
    pub const fn new(width: f32, height: f32) -> Self {
        Self {
            left: 0.0,
            top: 0.0,
            right: width,
            bottom: height,
        }
    }

    /// Creates a rectangle of `size` centered on `center`.
    pub fn centered(center: Point, size: Size) -> Self {
        let half_width = size.width / 2.0;
        let half_height = size.height / 2.0;
        Self {
            left: center.x - half_width,
            top: center.y - half_height,
            right: center.x + half_width,
            bottom: center.y + half_height,
        }
    }

    /// Returns a rectangle whose edges are ordered so width and height are non-negative.
    pub fn normalized(&self) -> Self {
        Self {
            left: self.left.min(self.right),
            top: self.top.min(self.bottom),
            right: self.left.max(self.right),
            bottom: self.top.max(self.bottom),
        }
    }

    /// This rectangle shrunk by `amount` on each side.
    #[must_use]
    pub fn inset(&self, amount: f32) -> Self {
        Self {
            left: self.left + amount,
            top: self.top + amount,
            right: self.right - amount,
            bottom: self.bottom - amount,
        }
    }

    /// Returns the whole pixels this normalized rectangle touches, grown by one pixel on
    /// each side for anti-aliased edges.
    #[must_use]
    pub fn pixel_cover(&self) -> Self {
        Self {
            left: self.left.floor() - 1.0,
            top: self.top.floor() - 1.0,
            right: self.right.ceil() + 1.0,
            bottom: self.bottom.ceil() + 1.0,
        }
    }

    /// Returns this rectangle with each edge moved to the nearest pixel boundary, keeping
    /// at least one pixel per axis, so thin bars stay solid and the gaps between them
    /// stay open.
    pub fn snapped_to_pixels(&self) -> Self {
        let snap = |start: f32, end: f32| {
            let (low, high) = (start.round(), end.round());
            (low, if high == low { low + 1.0 } else { high })
        };
        let rect = self.normalized();
        let (left, right) = snap(rect.left, rect.right);
        let (top, bottom) = snap(rect.top, rect.bottom);
        Self {
            left,
            top,
            right,
            bottom,
        }
    }

    pub fn width(&self) -> f32 {
        self.right - self.left
    }

    pub fn height(&self) -> f32 {
        self.bottom - self.top
    }

    /// Returns the top-left corner `(left, top)`.
    pub fn origin(&self) -> Point {
        Point::new(self.left, self.top)
    }

    /// Returns the width and height as a [`Size`].
    pub fn size(&self) -> Size {
        Size::new(self.width(), self.height())
    }

    /// Returns whether this rectangle has finite edges and finite, positive dimensions.
    pub fn is_valid(&self) -> bool {
        [
            self.left,
            self.top,
            self.right,
            self.bottom,
            self.width(),
            self.height(),
        ]
        .iter()
        .all(|value| value.is_finite())
            && self.width() > 0.0
            && self.height() > 0.0
    }

    /// Returns the overlap of both rectangles after normalizing their edges, or `None`
    /// when they do not overlap with positive, finite dimensions.
    pub fn intersection(&self, other: &Self) -> Option<Self> {
        let (a, b) = (self.normalized(), other.normalized());
        let overlap = Self {
            left: a.left.max(b.left),
            top: a.top.max(b.top),
            right: a.right.min(b.right),
            bottom: a.bottom.min(b.bottom),
        };
        overlap.is_valid().then_some(overlap)
    }

    /// Smallest rectangle containing both, assuming both are normalized.
    pub fn union(&self, other: &Self) -> Self {
        Self {
            left: self.left.min(other.left),
            top: self.top.min(other.top),
            right: self.right.max(other.right),
            bottom: self.bottom.max(other.bottom),
        }
    }

    /// Clamps a displacement so this normalized rectangle stays inside `page` on each axis.
    /// Oversized rectangles are frozen on that axis; the other axis can still move.
    ///
    /// Returns `None` when either rectangle or the displacement is invalid, or when the
    /// displacement limits overflow.
    pub fn clamp_translation(&self, delta: Point, page: &Self) -> Option<Point> {
        if !self.is_valid() || !page.is_valid() || !delta.is_finite() {
            return None;
        }
        let clamp = |start: f32, end: f32, page_start: f32, page_end: f32, delta: f32| {
            if end - start > page_end - page_start {
                return Some(0.0);
            }
            let min = page_start - start;
            let max = page_end - end;
            if !min.is_finite() || !max.is_finite() || min > max {
                return None;
            }
            Some(delta.clamp(min, max))
        };
        let result = Point {
            x: clamp(self.left, self.right, page.left, page.right, delta.x)?,
            y: clamp(self.top, self.bottom, page.top, page.bottom, delta.y)?,
        };
        let mut moved = *self;
        moved.translate(result);
        moved.is_valid().then_some(result)
    }

    /// Returns the point in the middle.
    #[must_use]
    pub fn center(&self) -> Point {
        Point::new(
            f32::midpoint(self.left, self.right),
            f32::midpoint(self.top, self.bottom),
        )
    }

    /// Returns whether a point lies inside or on this rectangle's boundary.
    pub fn contains(&self, point: Point) -> bool {
        let rect = self.normalized();
        point.x >= rect.left
            && point.x <= rect.right
            && point.y >= rect.top
            && point.y <= rect.bottom
    }

    /// Returns whether a point lies inside or on this rectangle's boundary.
    pub fn contains_point(&self, x: f32, y: f32) -> bool {
        let rect = self.normalized();
        x >= rect.left && x <= rect.right && y >= rect.top && y <= rect.bottom
    }

    /// Returns the Euclidean distance from a point to this rectangle.
    pub fn distance(&self, p: Point) -> f32 {
        (self.left - p.x)
            .max(0.0)
            .max(p.x - self.right)
            .hypot((self.top - p.y).max(0.0).max(p.y - self.bottom))
    }

    /// Returns how far this rectangle reaches out of `area` on the side where it does the most.
    pub fn distance_out_of(&self, area: &Self) -> f32 {
        let rect = self.normalized();
        let sides = [
            area.left - rect.left,
            area.top - rect.top,
            rect.right - area.right,
            rect.bottom - area.bottom,
        ];
        sides.into_iter().fold(0.0, f32::max)
    }

    /// Returns the axis-aligned transform mapping this rectangle's edges onto `target`'s.
    ///
    /// A `target` whose `top` lies below its `bottom` flips the vertical axis. Returns
    /// `None` when this rectangle's width or height is not finite and positive.
    pub fn transform_onto(&self, target: &Self) -> Option<Transform> {
        let (width, height) = (self.width(), self.height());
        let has_area = |extent: f32| extent.is_finite() && extent > 0.0;
        if !has_area(width) || !has_area(height) {
            return None;
        }
        let sx = target.width() / width;
        let sy = target.height() / height;
        Some(Transform::from_row(
            sx,
            0.0,
            0.0,
            sy,
            target.left - self.left * sx,
            target.top - self.top * sy,
        ))
    }
}

impl Rect<usize> {
    /// Creates an integer rectangle with the given size and its top-left corner at the origin.
    pub const fn from_size(width: usize, height: usize) -> Self {
        Self {
            left: 0,
            top: 0,
            right: width,
            bottom: height,
        }
    }

    /// Returns the rectangle width without underflowing for inverted edges.
    pub const fn width(&self) -> usize {
        self.right.saturating_sub(self.left)
    }

    /// Returns the rectangle height without underflowing for inverted edges.
    pub const fn height(&self) -> usize {
        self.bottom.saturating_sub(self.top)
    }

    /// Returns whether the rectangle has positive width and height.
    pub const fn is_valid(&self) -> bool {
        self.width() > 0 && self.height() > 0
    }
}

impl From<[f32; 4]> for Rect {
    fn from(arr: [f32; 4]) -> Self {
        Rect {
            left: arr[0],
            top: arr[1],
            right: arr[2],
            bottom: arr[3],
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::{point::Point, transform::Transform};

    use super::Rect;

    #[test]
    fn contains_point_checks_axis_aligned_coordinates() {
        let rect = Rect {
            left: 0.0,
            top: 0.0,
            right: 10.0,
            bottom: 10.0,
        };

        assert!(rect.contains_point(5.0, 5.0));
        assert!(rect.contains_point(0.0, 0.0));
        assert!(!rect.contains_point(11.0, 5.0));
    }

    #[test]
    fn normalized_orders_inverted_edges() {
        let rect: Rect = Rect {
            left: 10.0,
            top: 20.0,
            right: -5.0,
            bottom: -1.0,
        };

        assert_eq!(
            rect.normalized(),
            Rect {
                left: -5.0,
                top: -1.0,
                right: 10.0,
                bottom: 20.0,
            }
        );
    }

    #[test]
    fn is_valid_requires_finite_positive_dimensions() {
        assert!(Rect::new(10.0, 20.0).is_valid());
        assert!(!Rect::new(0.0, 20.0).is_valid());
        assert!(!Rect::new(10.0, 0.0).is_valid());
        assert!(!Rect::new(-10.0, 20.0).is_valid());

        let rect = Rect {
            left: 0.0,
            top: 0.0,
            right: f32::INFINITY,
            bottom: 20.0,
        };
        assert!(!rect.is_valid());
    }

    #[test]
    fn contains_includes_boundaries_and_normalizes_edges() {
        let rect = Rect {
            left: 10.0,
            top: 20.0,
            right: 0.0,
            bottom: 5.0,
        };

        assert!(rect.contains(Point::new(5.0, 10.0)));
        assert!(rect.contains(Point::new(0.0, 5.0)));
        assert!(rect.contains(Point::new(10.0, 20.0)));
        assert!(!rect.contains(Point::new(-1.0, 10.0)));
        assert!(!rect.contains(Point::new(5.0, 21.0)));
    }

    #[test]
    fn distance_computes_distance_from_point_to_rectangle() {
        let rect = Rect::new(10.0, 10.0);
        assert_eq!(rect.distance(Point::new(0.0, 0.0)), 0.0);
        assert_eq!(rect.distance(Point::new(20.0, 20.0)), 14.142136);
    }

    #[test]
    fn transform_onto_returns_size_ratio_transform() {
        let rect = Rect::new(10.0, 5.0);
        let other = Rect::new(40.0, 15.0);

        assert_eq!(
            rect.transform_onto(&other),
            Some(Transform::from_scale(4.0, 3.0))
        );
    }

    #[test]
    fn integer_rect_from_size_uses_origin_and_reports_dimensions() {
        let rect = Rect::<usize>::from_size(40, 15);

        assert_eq!(
            rect,
            Rect {
                left: 0,
                top: 0,
                right: 40,
                bottom: 15,
            }
        );
        assert_eq!(rect.width(), 40);
        assert_eq!(rect.height(), 15);
        assert!(rect.is_valid());
    }

    #[test]
    fn integer_rect_dimensions_saturate_for_inverted_edges() {
        let rect = Rect {
            left: 10_usize,
            top: 20_usize,
            right: 5_usize,
            bottom: 15_usize,
        };

        assert_eq!(rect.width(), 0);
        assert_eq!(rect.height(), 0);
        assert!(!rect.is_valid());
        assert!(!Rect::<usize>::from_size(0, 15).is_valid());
        assert!(!Rect::<usize>::from_size(40, 0).is_valid());
    }
}
