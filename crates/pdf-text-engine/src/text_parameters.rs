//! PDF text-state values that affect text layout.

use pdf_cmap::WritingMode;
use pdf_font::PDF_GLYPH_SPACE_UNITS_PER_EM;
use pdf_graphics::{point::Point, quad::Quad, rect::Rect};

/// The size and spacing of text, as text state operators set them.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TextParameters {
    /// Font size in text-space units.
    pub font_size: f32,
    /// Additional spacing applied after every character.
    pub character_spacing: f32,
    /// Additional spacing applied to PDF word-space characters.
    pub word_spacing: f32,
    /// Horizontal scale where `1.0` represents 100 percent.
    pub horizontal_scale: f32,
    /// Baseline rise in text-space units.
    pub rise: f32,
}

impl Default for TextParameters {
    fn default() -> Self {
        Self {
            font_size: 0.0,
            character_spacing: 0.0,
            word_spacing: 0.0,
            horizontal_scale: 1.0,
            rise: 0.0,
        }
    }
}

impl TextParameters {
    /// The pen movement of a glyph whose advance per unit of font size is `natural`.
    ///
    /// Font size, character spacing and, for a `word_space` glyph, word spacing apply along the
    /// writing direction; horizontal scaling applies to horizontal writing only.
    #[inline]
    pub(crate) fn advance(&self, natural: Point, word_space: bool, mode: WritingMode) -> Point {
        let word_spacing = if word_space { self.word_spacing } else { 0.0 };
        match mode {
            WritingMode::Horizontal => Point::new(
                (natural.x * self.font_size + self.character_spacing + word_spacing)
                    * self.horizontal_scale,
                natural.y * self.font_size,
            ),
            WritingMode::Vertical => Point::new(
                natural.x * self.font_size,
                natural.y * self.font_size + self.character_spacing + word_spacing,
            ),
        }
    }

    /// The pen movement of one numeric `TJ` adjustment.
    ///
    /// PDF adjustments have the opposite sign from pen movement and are expressed in thousandths
    /// of text space. Horizontal scaling affects horizontal writing only.
    #[inline]
    pub(crate) fn adjustment(&self, amount: f32, mode: WritingMode) -> Point {
        let adjustment = -amount / PDF_GLYPH_SPACE_UNITS_PER_EM * self.font_size;
        match mode {
            WritingMode::Horizontal => Point::new(adjustment * self.horizontal_scale, 0.0),
            WritingMode::Vertical => Point::new(0.0, adjustment),
        }
    }

    /// The `TJ` adjustment that moves the pen by `distance` along the writing direction, or
    /// `None` when none does because the text has no size.
    #[must_use]
    pub fn adjustment_for(&self, distance: Point, mode: WritingMode) -> Option<f32> {
        let (distance, unit) = match mode {
            WritingMode::Horizontal => (distance.x, self.font_size * self.horizontal_scale),
            WritingMode::Vertical => (distance.y, self.font_size),
        };
        let adjustment = -distance * PDF_GLYPH_SPACE_UNITS_PER_EM / unit;
        adjustment.is_finite().then_some(adjustment)
    }

    /// The area `cell` of a glyph in text space, in reading order: along the ascender side from
    /// where the glyph starts to where it ends, then back along the descender side.
    ///
    /// Vertical text runs down, with the right side in the place of the ascender side. A negative
    /// size or horizontal scale turns or mirrors the glyph.
    #[must_use]
    pub fn reading_quad(&self, cell: &Rect, mode: WritingMode) -> Quad {
        let (mut left, mut right) = (cell.left, cell.right);
        let (mut upper, mut lower) = (cell.bottom, cell.top);
        if self.font_size * self.horizontal_scale < 0.0 {
            std::mem::swap(&mut left, &mut right);
        }
        if self.font_size < 0.0 {
            std::mem::swap(&mut upper, &mut lower);
        }
        let upper_left = Point::new(left, upper);
        let upper_right = Point::new(right, upper);
        let lower_right = Point::new(right, lower);
        let lower_left = Point::new(left, lower);
        Quad {
            corners: match mode {
                WritingMode::Horizontal => [upper_left, upper_right, lower_right, lower_left],
                WritingMode::Vertical => [upper_right, lower_right, lower_left, upper_left],
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Point, TextParameters};
    use pdf_cmap::WritingMode::{Horizontal, Vertical};

    const PARAMETERS: TextParameters = TextParameters {
        font_size: 12.0,
        character_spacing: 1.0,
        word_spacing: 3.0,
        horizontal_scale: 0.5,
        rise: 0.0,
    };

    #[test]
    fn horizontal_advance_scales_spacing_with_the_glyph_width() {
        let natural = Point::new(0.5, -0.75);
        assert_eq!(
            PARAMETERS.advance(natural, false, Horizontal),
            Point::new(3.5, -9.0)
        );
        assert_eq!(
            PARAMETERS.advance(natural, true, Horizontal),
            Point::new(5.0, -9.0)
        );
    }

    #[test]
    fn vertical_advance_adds_spacing_to_y_and_ignores_horizontal_scale() {
        let natural = Point::new(0.5, -0.75);
        assert_eq!(
            PARAMETERS.advance(natural, false, Vertical),
            Point::new(6.0, -8.0)
        );
        assert_eq!(
            PARAMETERS.advance(natural, true, Vertical),
            Point::new(6.0, -5.0)
        );
    }

    #[test]
    fn horizontal_adjustment_scales_the_reversed_tj_offset() {
        assert_eq!(
            PARAMETERS.adjustment(250.0, Horizontal),
            Point::new(-1.5, 0.0)
        );
        assert_eq!(
            PARAMETERS.adjustment(-500.0, Horizontal),
            Point::new(3.0, 0.0)
        );
    }

    #[test]
    fn vertical_adjustment_reverses_the_tj_offset_without_scaling() {
        assert_eq!(
            PARAMETERS.adjustment(250.0, Vertical),
            Point::new(0.0, -3.0)
        );
        assert_eq!(
            PARAMETERS.adjustment(-500.0, Vertical),
            Point::new(0.0, 6.0)
        );
    }
}
