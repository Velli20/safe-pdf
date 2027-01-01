//! The order that the parts of a page are read in.

use pdf_graphics::rect::Rect;

/// The most parts whose order is found from how they are next to each other. More are read from top
/// to bottom.
const MOST_PARTS: usize = 300;
/// How much of the narrower of two parts has to be above or below the other one.
const LEAST_OVERLAP: f32 = 0.1;

/// The order to read the parts of a page in, which have these `bounds`, as indices. Columns are
/// read one after the other, unless something spans them. `is_right_to_left` tells whether the
/// column on the right is read first.
pub(crate) fn reading_order(bounds: &[Rect], is_right_to_left: bool) -> Vec<usize> {
    let bounds: Vec<Rect> = bounds
        .iter()
        .map(|area| {
            if !is_right_to_left {
                return *area;
            }
            Rect {
                left: -area.right,
                right: -area.left,
                ..*area
            }
        })
        .collect();
    let mut rest: Vec<(usize, Rect)> = bounds.iter().copied().enumerate().collect();
    rest.sort_by(|(_, a), (_, b)| a.top.total_cmp(&b.top).then(a.left.total_cmp(&b.left)));
    if rest.len() > MOST_PARTS {
        return rest.into_iter().map(|(index, _)| index).collect();
    }

    let mut order = Vec::with_capacity(rest.len());
    while !rest.is_empty() {
        let is_next = |(index, area): &(usize, Rect)| {
            let mut others = rest.iter().filter(|(other, _)| other != index);
            !others.any(|(_, other)| is_read_before(other, area, &bounds))
        };
        // Parts that overlap can each be before the other. The upper one comes first then.
        let next = rest.iter().position(is_next).unwrap_or_default();
        order.push(rest.remove(next).0);
    }
    order
}

/// Whether `first` is read before `second`, two of the areas in `all`.
fn is_read_before(first: &Rect, second: &Rect, all: &[Rect]) -> bool {
    if is_in_one_column(first, second) {
        return middle(first) < middle(second);
    }
    if first.left > second.left {
        return false;
    }
    let (top, bottom) = (
        middle(first).min(middle(second)),
        middle(first).max(middle(second)),
    );
    // What spans both columns between them ends the first one.
    !all.iter().any(|between| {
        let place = middle(between);
        let is_between = top < place && place < bottom;
        is_between && is_in_one_column(between, first) && is_in_one_column(between, second)
    })
}

/// Whether one of two areas is above the other.
fn is_in_one_column(a: &Rect, b: &Rect) -> bool {
    let overlap = a.right.min(b.right) - a.left.max(b.left);
    overlap > LEAST_OVERLAP * a.width().min(b.width())
}

/// How far down the middle of `area` is.
fn middle(area: &Rect) -> f32 {
    f32::midpoint(area.top, area.bottom)
}
