//! The places where ink ends, which line up along lines of text.

use num_traits::ToPrimitive;

use crate::ink::Ink;

/// How many points are looked at. Of more, every second one is left out, and so on.
const MOST_POINTS: usize = 60_000;
/// The fewest points that tell a direction.
const FEWEST_POINTS: usize = 200;

/// The end of some ink, in cells.
#[derive(Clone, Copy)]
struct EdgePoint {
    /// The place along the lines.
    along: f32,
    /// The place across the lines.
    across: f32,
}

/// The ends of ink on the side of lines of text where the letters stand.
pub(crate) struct EdgePoints {
    /// The points.
    points: Vec<EdgePoint>,
}

impl EdgePoints {
    /// The lower ends of ink, for lines that run across the page. `None` when there are too few.
    pub(crate) fn below(ink: &Ink) -> Option<Self> {
        let rows: Vec<&[bool]> = ink.rows().collect();
        let mut points = Vec::new();
        for (y, rows) in rows.windows(2).enumerate() {
            let [row, next] = rows else { continue };
            for (x, cells) in row.iter().zip(*next).enumerate() {
                if matches!(cells, (true, false)) {
                    points.push(EdgePoint::new(x, y)?);
                }
            }
        }
        Self::new(points)
    }

    /// The right ends of ink, for lines that run down the page. `None` when there are too few.
    pub(crate) fn beside(ink: &Ink) -> Option<Self> {
        let mut points = Vec::new();
        for (y, row) in ink.rows().enumerate() {
            for (x, cells) in row.windows(2).enumerate() {
                if matches!(cells, [true, false]) {
                    points.push(EdgePoint::new(y, x)?);
                }
            }
        }
        Self::new(points)
    }

    /// Keeps a part of `points` that is spread evenly.
    fn new(points: Vec<EdgePoint>) -> Option<Self> {
        if points.len() < FEWEST_POINTS {
            return None;
        }
        let step = points.len().div_ceil(MOST_POINTS).max(1);
        Some(Self {
            points: points.into_iter().step_by(step).collect(),
        })
    }

    /// How sharply the points divide into lines with the slope `degrees`. They are counted in rows
    /// of that slope, and next to a line there are suddenly fewer.
    pub(crate) fn sharpness(&self, degrees: f32) -> f32 {
        let slope = degrees.to_radians().tan();
        let places = || {
            self.points
                .iter()
                .map(|point| point.across - point.along * slope)
        };
        let first = places().fold(f32::INFINITY, f32::min);
        let last = places().fold(f32::NEG_INFINITY, f32::max);
        let Some(rows) = (last - first).to_usize() else {
            return 0.0;
        };
        let mut counts = vec![0.0_f32; rows.saturating_add(2)];
        for place in places() {
            let row = (place - first).to_usize();
            if let Some(count) = row.and_then(|row| counts.get_mut(row)) {
                *count += 1.0;
            }
        }
        let steps = counts.iter().zip(counts.iter().skip(1));
        steps.map(|(row, next)| (next - row).powi(2)).sum()
    }
}

impl EdgePoint {
    /// The point in the cell at `along` and `across`.
    fn new(along: usize, across: usize) -> Option<Self> {
        Some(Self {
            along: along.to_f32()?,
            across: across.to_f32()?,
        })
    }
}
