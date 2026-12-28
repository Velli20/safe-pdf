//! Lists of pages on the command line.

use std::{ops::RangeInclusive, str::FromStr};

use crate::cli_error::CliError;

/// Pages written as numbers and ranges, like `1-3,7`.
pub(crate) struct PageList {
    /// The ranges of zero-based indices, in the order given.
    ranges: Vec<RangeInclusive<usize>>,
}

impl PageList {
    /// The indices of the pages, which have to be in a document of `count` pages.
    pub(crate) fn within(&self, count: usize) -> Result<Vec<usize>, CliError> {
        let last = self.ranges.iter().map(|range| *range.end()).max();
        if let Some(index) = last.filter(|last| *last >= count) {
            return Err(CliError::NoSuchPage { index, count });
        }
        Ok(self.ranges.iter().cloned().flatten().collect())
    }
}

impl FromStr for PageList {
    type Err = String;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let index = |number: &str| {
            let number = number.trim().parse::<usize>().ok();
            number
                .and_then(|number| number.checked_sub(1))
                .ok_or_else(|| format!("{number:?} is not a page number"))
        };
        let ranges = text
            .split(',')
            .map(|part| {
                let (first, last) = part.split_once('-').unwrap_or((part, part));
                let (first, last) = (index(first)?, index(last)?);
                if first > last {
                    return Err(format!("{part} is not a range of pages"));
                }
                Ok(first..=last)
            })
            .collect::<Result<_, String>>()?;
        Ok(Self { ranges })
    }
}
