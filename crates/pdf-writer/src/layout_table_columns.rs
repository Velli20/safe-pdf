//! Widths of table columns.

use std::iter;

use crate::{
    error::{WriteError, WriteResult},
    layout_block::BlockMeasurer,
    layout_line_breaking::TOLERANCE,
    layout_table::{ColumnWidth, Table},
    layout_table_grid::TableGrid,
};

/// A column with the width it would have if there were no limit.
pub(crate) struct NaturalColumn {
    /// How the table sets the width.
    kind: ColumnWidth,
    /// The fixed width, or that of the content without breaking lines.
    pub(crate) width: f32,
}

/// The widths left to columns that are not fixed.
struct FlexibleWidths {
    /// The width of a column with content as wide as it needs, as a fraction of that.
    content_scale: f32,
    /// The width of a column for each unit of its share.
    share_unit: f32,
}

impl BlockMeasurer<'_> {
    /// The columns of `table` with their natural widths.
    ///
    /// # Errors
    /// Fails when the table is invalid or its text cannot be measured.
    pub(crate) fn natural_columns(&self, table: &Table) -> WriteResult<Vec<NaturalColumn>> {
        let mut columns: Vec<_> = table
            .columns
            .iter()
            .map(|kind| NaturalColumn {
                kind: *kind,
                width: match kind {
                    ColumnWidth::Fixed(width) => *width,
                    _ => 0.0,
                },
            })
            .collect();
        for rows in [&table.header, &table.body] {
            for cell in TableGrid::new(rows, columns.len())?.cells {
                let Some(column) = columns.get_mut(cell.column) else {
                    continue;
                };
                if cell.span.columns != 1 || matches!(column.kind, ColumnWidth::Fixed(_)) {
                    continue;
                }
                for block in cell.content {
                    let width = self.natural_width(block)? + table.cell_padding * 2.0;
                    column.width = column.width.max(width);
                }
            }
        }
        Ok(columns)
    }

    /// The left edge of each column of `table`, followed by the right edge of the last one.
    /// Together the columns are at most `available` wide.
    ///
    /// # Errors
    /// Fails when the fixed columns are wider, or as [`Self::natural_columns`] does.
    pub(crate) fn column_edges(&self, table: &Table, available: f32) -> WriteResult<Vec<f32>> {
        let columns = self.natural_columns(table)?;
        let fixed: f32 = columns
            .iter()
            .filter(|column| matches!(column.kind, ColumnWidth::Fixed(_)))
            .map(|column| column.width)
            .sum();
        if fixed > available + TOLERANCE {
            return Err(WriteError::ContentTooLarge("the columns are too wide"));
        }
        let flexible = FlexibleWidths::new(&columns, (available - fixed).max(0.0));
        let mut edge = 0.0;
        let edges = columns.iter().map(|column| {
            edge += match column.kind {
                ColumnWidth::Fixed(width) => width,
                ColumnWidth::Share(share) => share.max(0.0) * flexible.share_unit,
                ColumnWidth::Content => column.width * flexible.content_scale,
            };
            edge
        });
        Ok(iter::once(0.0).chain(edges).collect())
    }
}

impl FlexibleWidths {
    /// Divides `available` between the columns that are not fixed.
    fn new(columns: &[NaturalColumn], available: f32) -> Self {
        let mut content = 0.0;
        let mut content_count = 0.0;
        let mut shared = 0.0;
        let mut shared_count = 0.0;
        let mut shares = 0.0;
        for column in columns {
            match column.kind {
                ColumnWidth::Fixed(_) => {}
                ColumnWidth::Share(share) => {
                    shared += column.width;
                    shared_count += 1.0;
                    shares += share.max(0.0);
                }
                ColumnWidth::Content => {
                    content += column.width;
                    content_count += 1.0;
                }
            }
        }
        // When not everything fits, columns with a share keep at least an even part.
        let count: f32 = content_count + shared_count;
        let even_part = available * content_count / count.max(1.0);
        let content_width = content.min(even_part.max(available - shared));
        Self {
            content_scale: if content > 0.0 {
                content_width / content
            } else {
                1.0
            },
            share_unit: if shares > 0.0 {
                (available - content_width) / shares
            } else {
                0.0
            },
        }
    }
}
