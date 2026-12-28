//! The order of the pages of a document while it is edited.

use std::collections::BTreeSet;

use pdf_writer::{DocumentEditor, WriteError};

use crate::error::{WebError, WebResult};

/// The numbers of the pages in their current order.
///
/// The number of a page is the index it had when the document was opened. It stays the same when
/// pages are moved or removed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PageOrder(Vec<u32>);

impl PageOrder {
    /// The order of `count` pages that were not moved.
    pub(crate) fn unchanged(count: u32) -> Self {
        Self((0..count).collect())
    }

    /// Reads the order of the pages in the document of `editor`.
    pub(crate) fn read(editor: &mut DocumentEditor) -> WebResult<Self> {
        let numbers = editor.source_page_order()?.into_iter().map(|source| {
            let index = source.ok_or(WebError::InvalidInput("page without a number"))?;
            Ok(u32::try_from(index).map_err(WriteError::from)?)
        });
        Ok(Self(numbers.collect::<WebResult<_>>()?))
    }

    /// The numbers, in order.
    pub fn numbers(&self) -> &[u32] {
        &self.0
    }

    /// Whether the document still has the page `number`.
    pub fn contains(&self, number: u32) -> bool {
        self.0.contains(&number)
    }

    /// The current index of the page `number`.
    ///
    /// # Errors
    /// Fails when the document does not have it, or not any more.
    pub fn position(&self, number: u32) -> WebResult<usize> {
        self.0
            .iter()
            .position(|other| *other == number)
            .ok_or(WebError::UnknownPage(number))
    }

    /// The current indices of the pages `numbers`.
    ///
    /// # Errors
    /// Fails when there are none or the document does not have one of them.
    pub(crate) fn positions(&self, numbers: &BTreeSet<u32>) -> WebResult<BTreeSet<usize>> {
        if numbers.is_empty() {
            return Err(WebError::InvalidInput("no pages"));
        }
        numbers.iter().map(|page| self.position(*page)).collect()
    }
}
