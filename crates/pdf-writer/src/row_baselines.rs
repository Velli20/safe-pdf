//! Where the baselines of a changed paragraph are.

use pdf_page_content::ParagraphRow;

use crate::error::{WriteError, WriteResult};

/// The distance between the baselines of a paragraph with a single row, as a multiple of the font
/// size.
const USUAL_SPACING: f32 = 1.2;
/// The height of most fonts above the baseline, in fractions of the font size.
const USUAL_ASCENT: f32 = 0.75;

/// The distances between the rows of a paragraph.
#[derive(Debug, Clone, Copy)]
pub(crate) struct RowSpacing {
    /// That between the baselines of rows that are added.
    usual: f32,
    /// The new distance of all rows, if it changes.
    fixed: Option<f32>,
}

impl RowSpacing {
    /// The distances in a paragraph whose rows are `usual` apart and have text of the font size
    /// `size`. They become `fixed` if there is one.
    ///
    /// # Errors
    /// Fails when that is not positive.
    pub(crate) fn new(usual: Option<f32>, size: f32, fixed: Option<f32>) -> WriteResult<Self> {
        if fixed.is_some_and(|fixed| !fixed.is_finite() || fixed <= 0.0) {
            return Err(WriteError::UneditableObject(
                "its line spacing has to be positive",
            ));
        }
        Ok(Self {
            usual: usual.unwrap_or(USUAL_SPACING * size),
            fixed,
        })
    }
}

/// Finds the baselines of the rows, from the first to the last.
pub(crate) struct RowBaselines<'a> {
    /// The rows before the change.
    rows: &'a [ParagraphRow],
    /// The distances between them.
    spacing: RowSpacing,
    /// How many rows were placed.
    count: usize,
    /// How far the next row is below its place before the change.
    shift: f32,
}

impl<'a> RowBaselines<'a> {
    /// Starts at the first of `rows`.
    pub(crate) fn new(rows: &'a [ParagraphRow], spacing: RowSpacing) -> Self {
        Self {
            rows,
            spacing,
            count: 0,
            shift: 0.0,
        }
    }

    /// The baseline of the next row, whose largest text is `scale` times as large as before.
    pub(crate) fn next(&mut self, scale: f32) -> f32 {
        let index = self.count;
        self.count = self.count.saturating_add(1);
        let Some(above) = index.checked_sub(1) else {
            // The top of the paragraph stays where it is.
            let first = self.rows.first();
            self.shift = first.map_or(0.0, |row| (scale - 1.0) * USUAL_ASCENT * row.size);
            return self.before_change(index) + self.shift;
        };
        let distance = self.before_change(index) - self.before_change(above);
        let new = self.spacing.fixed.unwrap_or(scale * distance);
        self.shift += new - distance;
        self.before_change(index) + self.shift
    }

    /// The baseline that the row with this `index` had, or would have had after the last one.
    fn before_change(&self, index: usize) -> f32 {
        if let Some(row) = self.rows.get(index) {
            return row.baseline;
        }
        let last = self.rows.last().map_or(0.0, |row| row.baseline);
        let added = self.rows.len()..=index;
        last + added.map(|_| self.spacing.usual).sum::<f32>()
    }
}
