use num_traits::ToPrimitive;

use crate::QuarterTurn;

/// A generic two-dimensional size value with a `f32` default coordinate type.
///
/// The type stores the width and height as a width/height pair and is intended
/// as the reusable size analogue for the crate's other geometry models.
#[derive(Debug, Default, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(
    feature = "typescript",
    ts(export_to = "annotation_contract.ts", concrete(T = f32))
)]
pub struct Size<T = f32> {
    /// The horizontal dimension of the size.
    pub width: T,
    /// The vertical dimension of the size.
    pub height: T,
}

impl<T> Size<T> {
    /// Creates a new size from the supplied width and height.
    pub const fn new(width: T, height: T) -> Self {
        Self { width, height }
    }

    /// Returns the size after `turn`, which swaps the width and height when it is sideways.
    pub fn quarter_turned(self, turn: QuarterTurn) -> Self {
        match turn {
            QuarterTurn::Clockwise90 | QuarterTurn::Clockwise270 => {
                Self::new(self.height, self.width)
            }
            QuarterTurn::None | QuarterTurn::Half => self,
        }
    }
}

impl Size<f32> {
    /// An ISO A4 page, in points.
    pub const A4: Self = Self::new(595.276, 841.89);
    /// A US Letter page, in points.
    pub const LETTER: Self = Self::new(612.0, 792.0);

    /// Returns `true` when the width and height are finite and strictly positive.
    pub fn validate(&self) -> bool {
        self.width.is_finite() && self.height.is_finite() && self.width > 0.0 && self.height > 0.0
    }

    /// Rounds both dimensions up to whole pixels, or returns `None` unless both are
    /// positive and representable.
    pub fn to_pixels(&self) -> Option<Size<u32>> {
        let pixels = |extent: f32| extent.ceil().to_u32().filter(|pixels| *pixels > 0);
        Some(Size::new(pixels(self.width)?, pixels(self.height)?))
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn size_f32_validate_reports_finite_positive_dimensions() {
        use crate::size::Size;

        let size = Size::new(10.0, 20.0);
        assert!(size.validate());

        let invalid = Size {
            width: f32::INFINITY,
            height: 20.0,
        };
        assert!(!invalid.validate());
    }
}
