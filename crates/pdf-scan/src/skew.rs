//! How far a page was turned when it was scanned.

use pdf_graphics::PageImage;

use crate::{edge_points::EdgePoints, ink::Ink};

/// The steps of the first search to either side, which are half a degree.
const COARSE_STEPS: i8 = 30;
/// The steps of the second search to either side, which are a twentieth of a degree.
const FINE_STEPS: i8 = 10;
/// How much sharper the lines are at the best angle than at a common one, at least.
const LEAST_DISTINCTION: f32 = 1.8;

/// The angle by which the lines of a page are turned from the edges of its image.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Skew {
    /// The clockwise angle in degrees.
    pub degrees: f32,
}

/// The angle at which lines are the sharpest.
struct SharpestAngle {
    /// The angle in degrees.
    degrees: f32,
    /// How many times sharper they are than at a common angle.
    distinction: f32,
}

impl Skew {
    /// Measures the skew of `image`, which should show a whole page at 100 DPI or more.
    ///
    /// Lines of text can run across or down the page. `None` when they are turned by 15 degrees
    /// or more, or there are too few of them to tell, as on a photograph. Pages that lie on their
    /// side or upside down are not noticed.
    #[must_use]
    pub fn measure(image: &PageImage<'_>) -> Option<Self> {
        let ink = Ink::of(image)?;
        let across = EdgePoints::below(&ink).and_then(|edges| SharpestAngle::find(&edges));
        // Turning the page clockwise moves the lower ends of lines that run down to the left.
        let down = EdgePoints::beside(&ink)
            .and_then(|edges| SharpestAngle::find(&edges))
            .map(|angle| SharpestAngle {
                degrees: -angle.degrees,
                ..angle
            });
        let angles = across.into_iter().chain(down);
        let best = angles.reduce(|first, second| {
            if second.distinction > first.distinction {
                second
            } else {
                first
            }
        })?;
        (best.distinction >= LEAST_DISTINCTION).then_some(Self {
            degrees: best.degrees,
        })
    }
}

impl SharpestAngle {
    /// Finds the slope that divides `edges` into lines best. `None` when that is the steepest one
    /// looked at, since a steeper one could be better.
    fn find(edges: &EdgePoints) -> Option<Self> {
        let coarse = (-COARSE_STEPS..=COARSE_STEPS).map(|step| f32::from(step) / 2.0);
        let mut candidates: Vec<Self> = coarse.map(|degrees| Self::at(degrees, edges)).collect();
        candidates.sort_by(|first, second| first.distinction.total_cmp(&second.distinction));
        let common = candidates.get(candidates.len() / 2)?.distinction;
        let coarse = candidates.pop()?;
        if coarse.degrees.abs() >= f32::from(COARSE_STEPS) / 2.0 || common <= 0.0 {
            return None;
        }
        let middle = coarse.degrees;
        let fine = (-FINE_STEPS..=FINE_STEPS).map(|step| middle + f32::from(step) / 20.0);
        let best = fine
            .map(|degrees| Self::at(degrees, edges))
            .fold(coarse, |best, candidate| {
                if candidate.distinction > best.distinction {
                    candidate
                } else {
                    best
                }
            });
        Some(Self {
            distinction: best.distinction / common,
            ..best
        })
    }

    /// The sharpness of `edges` at `degrees`, not compared to other angles yet.
    fn at(degrees: f32, edges: &EdgePoints) -> Self {
        Self {
            degrees,
            distinction: edges.sharpness(degrees),
        }
    }
}
