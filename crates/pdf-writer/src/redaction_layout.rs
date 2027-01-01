//! New places for the text around removed text.
//!
//! The place of text after removed text tells how wide the latter was, and with the widths of the
//! font often what it said. So the rest of a row is set anew: glyphs follow each other at their
//! natural advance, gaps between words all have the same width, and so does what stands for a
//! removed text. After an area, text continues at a fixed distance from the area.

use std::{
    collections::{BTreeMap, BTreeSet},
    ops::Range,
};

use pdf_content_stream_operators::{PdfTextItem, variants::PdfOperatorVariant};
use pdf_graphics::{ConvexArea, point::Point, quad::Quad, transform::Transform};
use pdf_page_content::{
    GlyphPosition, PageContent, PageObject, PageObjectId, TextGlyph, TextObject,
};

use crate::redaction_removals::{NodeRemovals, RemovalCause};

/// The width that stands for a removed text, in fractions of the font size.
const REMOVED_WIDTH: f32 = 3.0;
/// The width of every gap between words that no space stands for, in fractions of the font size.
const GAP_WIDTH: f32 = 0.25;
/// The narrowest gap that separates words, in fractions of the font size.
const NARROWEST_GAP: f32 = 0.18;
/// The widest gap within a row, in fractions of the font size. Text after a wider one is placed on
/// its own.
const WIDEST_GAP: f32 = 2.0;
/// How far texts of the same row can overlap, in fractions of the font size.
const DEEPEST_OVERLAP: f32 = 0.5;
/// How far the baseline can move within a row, in fractions of the font size.
const BASELINE_SHIFT: f32 = 0.5;
/// How many places there are for text in a unit of the page.
const GRID: f32 = 64.0;
/// The extent of glyphs below and above the baseline, in fractions of the font size.
const GLYPH_EXTENT: Range<f32> = -0.25..0.9;
/// The extent of underlines and backgrounds of a row, in fractions of the font size.
const DECORATED_EXTENT: Range<f32> = -0.5..1.4;

/// Codes to show at a new place.
#[derive(Debug, Clone)]
pub(crate) struct PlacedCodes {
    /// The text matrix.
    pub(crate) matrix: Transform,
    /// The codes, without adjustments between them.
    pub(crate) codes: Vec<u8>,
}

/// The rows of a content stream from which text is removed.
#[derive(Debug, Default)]
pub(crate) struct RedactedRows {
    /// What the text objects of the rows show, in place of all they did.
    pub(crate) objects: BTreeMap<PageObjectId, Vec<PlacedCodes>>,
    /// Where on the page something stands for removed text.
    pub(crate) marks: Vec<Quad>,
    /// The extents that the rows had, with their underlines and backgrounds.
    pub(crate) extents: Vec<ConvexArea>,
}

/// The direction of a row, for measuring along and across it.
#[derive(Debug, Clone, Copy)]
struct RowDirection {
    /// The unit vector along the row.
    along: Point,
    /// The font size on the page.
    size: f32,
}

impl RowDirection {
    /// The direction of the text `object`.
    fn of(object: &PageObject, text: &TextObject) -> Option<Self> {
        let text_to_page = object.text_to_page()?;
        let origin = text_to_page.map_point(Point::new(0.0, 0.0));
        let sign = text.parameters.font_size.signum();
        let step = if text.is_horizontal() {
            Point::new(sign, 0.0)
        } else {
            Point::new(0.0, -sign)
        };
        let end = text_to_page.map_point(step);
        let (x, y) = (end.x - origin.x, end.y - origin.y);
        let length = x.hypot(y);
        let size = object.font_size()?;
        let is_usable = length.is_finite() && length > 0.0 && size.is_finite() && size > 0.0;
        is_usable.then(|| Self {
            along: Point::new(x / length, y / length),
            size,
        })
    }

    /// The distance of `point` along the row.
    fn distance(&self, point: Point) -> f32 {
        point.x * self.along.x + point.y * self.along.y
    }

    /// The distance of `point` across the row.
    fn height(&self, point: Point) -> f32 {
        point.y * self.along.x - point.x * self.along.y
    }

    /// The point at these distances.
    fn point(&self, distance: f32, height: f32) -> Point {
        Point::new(
            self.along.x * distance - self.along.y * height,
            self.along.y * distance + self.along.x * height,
        )
    }

    /// The rectangle between these distances, around a baseline at `height`.
    fn quad(&self, distances: Range<f32>, height: f32, extent: &Range<f32>) -> Quad {
        let lower = height + extent.start * self.size;
        let upper = height + extent.end * self.size;
        Quad {
            corners: [
                self.point(distances.start, lower),
                self.point(distances.end, lower),
                self.point(distances.end, upper),
                self.point(distances.start, upper),
            ],
        }
    }

    /// Whether `other` runs in the same direction.
    fn is_same(&self, other: &Self) -> bool {
        self.along.x * other.along.x + self.along.y * other.along.y > 0.999
    }
}

/// A text object of a row, measured along it.
struct RowText<'a> {
    /// The object.
    object: &'a PageObject,
    /// Its text.
    text: &'a TextObject,
    /// Its direction.
    direction: RowDirection,
    /// Where it starts and ends.
    distances: Range<f32>,
    /// Where its baseline is.
    height: f32,
}

impl<'a> RowText<'a> {
    /// Measures `object`; `None` when it is no text with a place.
    fn new(object: &'a PageObject) -> Option<Self> {
        let text = object.text()?;
        let direction = RowDirection::of(object, text)?;
        let text_to_page = object.text_to_page()?;
        let first = text_to_page.map_point(text.glyphs.first()?.offset);
        let last = text_to_page.map_point(text.glyphs.last()?.end());
        let (start, end) = (direction.distance(first), direction.distance(last));
        Some(Self {
            object,
            text,
            direction,
            distances: start.min(end)..start.max(end),
            height: direction.height(first),
        })
    }

    /// Whether it continues the row that `other` is in, before or after it.
    fn adjoins(&self, other: &Self) -> bool {
        let size = self.direction.size.max(other.direction.size);
        let is_level = (self.height - other.height).abs() <= BASELINE_SHIFT * size;
        let after = self.distances.start - other.distances.end;
        let before = other.distances.start - self.distances.end;
        let is_near = [after, before]
            .iter()
            .any(|gap| (-DEEPEST_OVERLAP * size..=WIDEST_GAP * size).contains(gap));
        self.direction.is_same(&other.direction) && is_level && is_near
    }
}

impl RedactedRows {
    /// Sets the rows of `content` anew from which `removals` take glyphs, clear of `areas`.
    pub(crate) fn new(
        content: &PageContent,
        removals: &NodeRemovals<'_>,
        areas: &[ConvexArea],
    ) -> Self {
        let touched: BTreeSet<PageObjectId> =
            removals.glyphs.keys().map(|glyph| glyph.object).collect();
        let mut rows = Self::default();
        let mut remaining: Vec<RowText<'_>> =
            content.objects.iter().filter_map(RowText::new).collect();
        while let Some(index) = remaining
            .iter()
            .position(|text| touched.contains(&text.object.id))
        {
            let mut row = vec![remaining.remove(index)];
            // Whatever adjoins one that was added belongs to the row as well.
            while let Some(index) = remaining
                .iter()
                .position(|text| row.iter().any(|member| text.adjoins(member)))
            {
                row.push(remaining.remove(index));
            }
            rows.set(row, &content.stream.operators, removals, areas);
        }
        // Text without a place cannot be set anew.
        for object in touched {
            rows.objects.entry(object).or_default();
        }
        rows
    }

    /// Sets one row.
    fn set(
        &mut self,
        mut row: Vec<RowText<'_>>,
        operators: &[PdfOperatorVariant],
        removals: &NodeRemovals<'_>,
        areas: &[ConvexArea],
    ) {
        row.sort_by(|first, second| first.distances.start.total_cmp(&second.distances.start));
        let Some(first) = row.first() else {
            return;
        };
        let direction = first.direction;
        let start = first.distances.start;
        let end = row
            .iter()
            .map(|text| text.distances.end)
            .fold(start, f32::max);
        let distances = start - direction.size..end + direction.size;
        let extent = direction.quad(distances, first.height, &DECORATED_EXTENT);
        self.extents.extend(ConvexArea::new(&extent));

        let mut setter = RowSetter {
            operators,
            direction,
            areas,
            position: start,
            previous_end: None,
            is_after_space: false,
            is_removing: false,
            marks: Vec::new(),
        };
        for text in &row {
            let placed = setter.place(text, removals);
            self.objects.insert(text.object.id, placed);
        }
        self.marks.extend(setter.marks);
    }
}

/// Places the glyphs of a row one after another.
struct RowSetter<'a> {
    /// The operators of the content.
    operators: &'a [PdfOperatorVariant],
    /// The direction of the row.
    direction: RowDirection,
    /// The areas that nothing is placed in.
    areas: &'a [ConvexArea],
    /// Where the next glyph goes.
    position: f32,
    /// Where the glyph before it ended originally.
    previous_end: Option<f32>,
    /// Whether that glyph is a space.
    is_after_space: bool,
    /// Whether that glyph is part of a removed text.
    is_removing: bool,
    /// What stands for removed text.
    marks: Vec<Quad>,
}

impl<'a> RowSetter<'a> {
    /// The bytes of the code of `glyph`, which `object` shows.
    fn codes_of(&self, object: &PageObject, glyph: &TextGlyph) -> &'a [u8] {
        let operator = self.operators.get(object.operators.start);
        let items = operator.and_then(PdfOperatorVariant::shown_text);
        match items.and_then(|items| items.get(glyph.item)) {
            Some(PdfTextItem::Text(codes)) => codes.get(glyph.bytes.clone()).unwrap_or_default(),
            _ => &[],
        }
    }

    /// Places the glyphs of `row_text` that stay.
    fn place(&mut self, row_text: &RowText<'_>, removals: &NodeRemovals<'_>) -> Vec<PlacedCodes> {
        let RowText {
            object,
            text,
            direction,
            height,
            ..
        } = row_text;
        let Some(text_to_page) = object.text_to_page() else {
            return Vec::new();
        };
        // Without the place, so that rounding does not depend on it.
        let scaling = Transform {
            tx: 0.0,
            ty: 0.0,
            ..text_to_page
        };
        let mut placed: Vec<PlacedCodes> = Vec::new();
        // Where the last of them ends, if more can be added to it.
        let mut run_end = None;
        for (index, glyph) in text.glyphs.iter().enumerate() {
            let origin = text_to_page.map_point(glyph.offset);
            let start = self.direction.distance(origin);
            let is_space = is_space(glyph);
            // A space has a width of its own, whatever justified the line.
            let is_spaced = is_space || self.is_after_space;
            self.is_after_space = is_space;
            let gap = self.previous_end.map_or(0.0, |end| start - end);
            let is_word_gap = !is_spaced && gap > NARROWEST_GAP * direction.size;
            let codes = self.codes_of(object, glyph);
            let advance = natural_advance(text, glyph, codes);
            let width = direction.distance(scaling.map_point(advance));
            let scale = if text.is_horizontal() {
                text.parameters.horizontal_scale
            } else {
                1.0
            };
            self.previous_end = Some(start + width * scale);
            let position = GlyphPosition {
                object: object.id,
                glyph: index,
            };
            match removals.glyphs.get(&position) {
                Some(cause) => {
                    let quad = direction.quad(start..start + width, *height, &GLYPH_EXTENT);
                    self.remove(*cause, &quad, *height, direction.size);
                    run_end = None;
                    continue;
                }
                None if is_word_gap && !self.is_removing => {
                    self.position += GAP_WIDTH * direction.size;
                }
                None => {}
            }
            self.is_removing = false;
            self.avoid_areas(width, *height, direction);
            let is_continued = run_end == Some(self.position);
            match placed.last_mut().filter(|_| is_continued) {
                Some(run) => run.codes.extend_from_slice(codes),
                None => {
                    self.position = on_grid(self.position);
                    let height = self.direction.height(origin);
                    let target = self.direction.point(self.position, height);
                    if let Some(matrix) = matrix_at(object, text, target) {
                        placed.push(PlacedCodes {
                            matrix,
                            codes: codes.to_vec(),
                        });
                    }
                }
            }
            self.position += width;
            run_end = Some(self.position);
        }
        placed
    }

    /// Moves on from a removed glyph that was at `quad`, in text of `size` with its baseline at
    /// `height`.
    fn remove(&mut self, cause: RemovalCause, quad: &Quad, height: f32, size: f32) {
        match cause {
            RemovalCause::Text if self.is_removing => {}
            RemovalCause::Text => {
                let direction = RowDirection {
                    size,
                    ..self.direction
                };
                self.avoid_areas(REMOVED_WIDTH * size, height, &direction);
                self.position = on_grid(self.position);
                let end = self.position + REMOVED_WIDTH * size;
                let mark = direction.quad(self.position..end, height, &GLYPH_EXTENT);
                self.marks.push(mark);
                self.position = end;
                self.is_removing = true;
            }
            RemovalCause::Area => {
                let covering = self.areas.iter();
                let covering = covering.filter(|area| area.overlaps(&quad.corners));
                let ends = covering.filter_map(|area| Some(self.extent_of(area, quad)?.end));
                let end = ends.fold(self.position, f32::max);
                self.position = end;
                self.is_removing = false;
            }
        }
    }

    /// Moves on until a glyph of `width` with its baseline at `height` is clear of all areas.
    fn avoid_areas(&mut self, width: f32, height: f32, direction: &RowDirection) {
        for _ in self.areas {
            let distances = self.position..self.position + width;
            let quad = direction.quad(distances, height, &DECORATED_EXTENT);
            let covering = self.areas.iter();
            let covering = covering.filter(|area| area.overlaps(&quad.corners));
            let ends = covering.filter_map(|area| Some(self.extent_of(area, &quad)?.end));
            let Some(end) = ends.reduce(f32::max) else {
                return;
            };
            self.position = self.position.max(end);
        }
    }

    /// Where `area` starts and ends along the row, at the height of `quad`, with some distance.
    fn extent_of(&self, area: &ConvexArea, quad: &Quad) -> Option<Range<f32>> {
        let heights = quad.corners.map(|corner| self.direction.height(corner));
        let lower = heights.into_iter().reduce(f32::min)?;
        let upper = heights.into_iter().reduce(f32::max)?;
        let ends = area.corners().iter();
        let ends: Vec<f32> = ends
            .map(|corner| self.direction.distance(*corner))
            .collect();
        let first = ends.iter().copied().reduce(f32::min)? - 1.0;
        let last = ends.iter().copied().reduce(f32::max)? + 1.0;
        let band = ConvexArea::new(&Quad {
            corners: [
                self.direction.point(first, lower),
                self.direction.point(last, lower),
                self.direction.point(last, upper),
                self.direction.point(first, upper),
            ],
        })?;
        let covered = band.clip(area.corners());
        let ends = covered.iter().map(|point| self.direction.distance(*point));
        let distance = GAP_WIDTH * self.direction.size;
        let start = ends.clone().reduce(f32::min)? - distance;
        Some(start..ends.reduce(f32::max)? + distance)
    }
}

/// Whether `glyph` shows nothing but a space.
fn is_space(glyph: &TextGlyph) -> bool {
    let characters = glyph.unicode.as_slice();
    !characters.is_empty() && characters.iter().all(|character| character.is_whitespace())
}

/// The place next to `position` in steps that hide how it was rounded, which depends on where text
/// was before.
fn on_grid(position: f32) -> f32 {
    (position * GRID).round() / GRID
}

/// How far `glyph` of `text` moves in text space without additional spacing and horizontal scaling.
fn natural_advance(text: &TextObject, glyph: &TextGlyph, codes: &[u8]) -> Point {
    let parameters = &text.parameters;
    let word_spacing = match codes {
        [b' '] => parameters.word_spacing,
        _ => 0.0,
    };
    let spacing = parameters.character_spacing + word_spacing;
    if text.is_horizontal() {
        let advance = glyph.advance.x / parameters.horizontal_scale - spacing;
        Point::new(if advance.is_finite() { advance } else { 0.0 }, 0.0)
    } else {
        Point::new(0.0, glyph.advance.y - spacing)
    }
}

/// The text matrix that places the origin of the text `object` at `target` on the page.
fn matrix_at(object: &PageObject, text: &TextObject, target: Point) -> Option<Transform> {
    let origin = object.transform.try_inverse().ok()?.map_point(target);
    Some(Transform {
        tx: origin.x,
        ty: origin.y,
        ..text.start.matrix
    })
}
