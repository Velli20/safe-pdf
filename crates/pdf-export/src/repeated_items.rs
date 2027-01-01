//! Page headers and footers.

use std::collections::HashMap;

use num_traits::ToPrimitive;

use crate::{
    page_item::{ItemContent, PageItem},
    page_space::PageSpace,
};

/// The part of the height at the top and bottom of a page where headers and footers are.
const MARGIN_SHARE: f32 = 0.15;
/// How far the same header can move between pages, in points.
const LARGEST_SHIFT: f32 = 6.0;
/// The fewest pages that repeat a header.
const FEWEST_PAGES: usize = 3;
/// The most rows of a header.
const MOST_ROWS: usize = 2;

/// A page with its items.
pub(crate) struct ReadPage {
    /// How it is displayed.
    pub(crate) space: PageSpace,
    /// What is on it, in reading order.
    pub(crate) items: Vec<PageItem>,
}

/// What a header shows, and about where.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct HeaderKey {
    /// The text with the same character for all numbers, or the image.
    content: HeaderContent,
    /// How many steps from the top of the page it is.
    step: i64,
}

/// What a header shows.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
enum HeaderContent {
    /// A text.
    Text(String),
    /// The index of an image.
    Image(usize),
}

impl ReadPage {
    /// Describes `item` of this page, if it is where headers and footers are.
    fn header_key(&self, item: &PageItem) -> Option<HeaderKey> {
        let height = self.space.size.height;
        let is_at_top = item.bounds.bottom <= MARGIN_SHARE * height;
        let is_at_bottom = item.bounds.top >= (1.0 - MARGIN_SHARE) * height;
        if !is_at_top && !is_at_bottom {
            return None;
        }
        let content = match &item.content {
            ItemContent::Text(text) if text.rows <= MOST_ROWS => {
                HeaderContent::Text(without_numbers(&text.clone().into_whole_text().text()))
            }
            ItemContent::Image(image) => HeaderContent::Image(image.image),
            _ => return None,
        };
        let middle = f32::midpoint(item.bounds.top, item.bounds.bottom);
        Some(HeaderKey {
            content,
            step: (middle / LARGEST_SHIFT).round().to_i64()?,
        })
    }
}

/// Leaves out what repeats at the top or bottom of a third of `pages`, and at least of three.
pub(crate) fn leave_out_headers(pages: &mut [ReadPage]) {
    let mut counts: HashMap<HeaderKey, usize> = HashMap::new();
    for page in &*pages {
        let mut keys: Vec<_> = page
            .items
            .iter()
            .filter_map(|item| page.header_key(item))
            .collect();
        keys.sort_by_key(|key| key.step);
        keys.dedup();
        for key in keys {
            let count = counts.entry(key).or_default();
            *count = count.saturating_add(1);
        }
    }
    let fewest = FEWEST_PAGES.max(pages.len().div_ceil(3));
    for page in pages {
        let items = std::mem::take(&mut page.items);
        let is_header = |item: &PageItem| {
            let count = page.header_key(item).and_then(|key| counts.get(&key));
            count.is_some_and(|count| *count >= fewest)
        };
        let items = items.into_iter().filter(|item| !is_header(item)).collect();
        page.items = items;
    }
}

/// `text` with one `#` for each number.
fn without_numbers(text: &str) -> String {
    let mut result = String::new();
    for character in text.chars() {
        if !character.is_numeric() {
            result.push(character);
        } else if !result.ends_with('#') {
            result.push('#');
        }
    }
    result
}
