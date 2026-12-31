//! The cells of comb fields, which space the characters of their value evenly.
use crate::style::Alignment;
use num_traits::ToPrimitive;
use pdf_graphics::rect::Rect;

/// Equally wide cells beside each other, which hold one character each.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CombCells {
    /// The number of cells, which is positive.
    pub count: u32,
    /// The area the cells divide.
    pub area: Rect,
    /// The cells that text with fewer characters fills: the first ones, the last ones, or
    /// those nearest the middle.
    pub alignment: Alignment,
}

/// A character of comb text in its cell.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CombCharacter {
    /// The character.
    pub character: char,
    /// The edges of its cell.
    pub bounds: Rect,
}

impl CombCells {
    /// The width of each cell.
    #[must_use]
    pub fn cell_width(&self) -> f32 {
        self.count
            .to_f32()
            .map_or(0.0, |count| self.area.width() / count)
    }

    /// The characters of `text` in their cells. Those beyond the last cell are left out.
    pub fn place<'t>(&self, text: &'t str) -> impl Iterator<Item = CombCharacter> + use<'t> {
        let area = self.area;
        let width = self.cell_width();
        let limit = self.count.to_usize().unwrap_or(usize::MAX);
        let characters = text.chars().take(limit);
        let used = characters.clone().count().to_u32().unwrap_or(self.count);
        let first = self
            .alignment
            .leading_cells(self.count.saturating_sub(used));
        (first..).zip(characters).map(move |(index, character)| {
            let left = area.left + index.to_f32().unwrap_or(0.0) * width;
            CombCharacter {
                character,
                bounds: Rect {
                    left,
                    right: left + width,
                    ..area
                },
            }
        })
    }
}
