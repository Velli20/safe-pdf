//! Forms on the command line.

use std::{num::ParseIntError, str::FromStr};

use pdf_page_content::PageObjectId;

/// The way from a page to a form on it, written as identities like `4,0`: that of a form on the
/// page, then of a form in that one, and so on. The empty one is the page itself.
#[derive(Default)]
pub(crate) struct FormPath {
    /// The identities.
    pub(crate) forms: Vec<PageObjectId>,
}

impl FromStr for FormPath {
    type Err = ParseIntError;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let forms = text
            .split(',')
            .map(|id| id.trim().parse().map(PageObjectId));
        Ok(Self {
            forms: forms.collect::<Result<_, _>>()?,
        })
    }
}
