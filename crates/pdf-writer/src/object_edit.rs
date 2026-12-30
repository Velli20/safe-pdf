//! Changes to one object of a page.

use std::ops::Range;

use pdf_font_embedding::EmbeddedFont;
use pdf_graphics::{Size, point::Point, rect::Rect, transform::Transform};
use pdf_image::ImageXObject;
use pdf_object_writer::ObjectRef;
use pdf_page_content::TextObject;

use crate::{
    color::ColorSpec,
    error::{WriteError, WriteResult},
    placed_text::ObjectLayout,
};

/// The look of an object. What is `None` stays as it is.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ObjectStyle {
    /// The color of text and the interior of paths.
    pub fill: Option<ColorSpec>,
    /// The color of outlines.
    pub stroke: Option<ColorSpec>,
    /// The size text appears at on the page, in points.
    pub font_size: Option<f32>,
}

/// How an image fills the place of the one it replaces.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ImageFit {
    /// Keeps its proportions, centered.
    #[default]
    Contain,
    /// Is stretched over all of it.
    Fill,
}

impl ImageFit {
    /// The matrix that shrinks the unit square, which `to_page` maps to the place of an image,
    /// to what an image of `size` fills of it. `None` when it fills all of it.
    pub(crate) fn placement(self, size: Option<Size>, to_page: &Transform) -> Option<Transform> {
        let size = size.filter(|_| self == Self::Contain)?;
        let place = to_page.axis_scales();
        let scale = (place.width / size.width).min(place.height / size.height);
        let width = scale * size.width / place.width;
        let height = scale * size.height / place.height;
        if !width.is_finite() || !height.is_finite() {
            return None;
        }
        Some(Transform::from_row(
            width,
            0.0,
            0.0,
            height,
            (1.0 - width) / 2.0,
            (1.0 - height) / 2.0,
        ))
    }
}

/// The changes to one object.
#[derive(Debug, Default)]
pub(crate) struct ObjectEdit {
    /// Whether the object is removed, whatever else is changed.
    pub(crate) is_deleted: bool,
    /// Moves the object within page space.
    pub(crate) transform: Option<Transform>,
    /// The new look, with the font size as the font operator takes it.
    pub(crate) style: ObjectStyle,
    /// The changes to its text, which do not overlap, in order.
    pub(crate) text: Vec<TextEdit>,
    /// Where all of its text is shown, if it was laid out again. There are no other changes to the
    /// text then.
    pub(crate) layout: Option<ObjectLayout>,
    /// The image drawn instead.
    pub(crate) image: Option<ImageReplacement>,
    /// The part of the image that stays visible, in the unit square it is drawn in.
    pub(crate) crop: Option<Rect>,
}

impl ObjectEdit {
    /// Whether it shows other text than before.
    pub(crate) fn changes_text(&self) -> bool {
        let layout = self.layout.as_ref();
        !self.text.is_empty() || layout.is_some_and(|layout| layout.changes_text)
    }

    /// Changes nothing.
    pub(crate) const UNCHANGED: &Self = &Self {
        is_deleted: false,
        transform: None,
        style: ObjectStyle {
            fill: None,
            stroke: None,
            font_size: None,
        },
        text: Vec::new(),
        layout: None,
        image: None,
        crop: None,
    };

    /// The matrix that moves the object when it is applied to a user space that `to_page` maps
    /// to page space, or `None` when the object is not moved.
    ///
    /// # Errors
    /// Fails when `to_page` has no inverse.
    pub(crate) fn transform_within(&self, to_page: &Transform) -> WriteResult<Option<Transform>> {
        let Some(transform) = &self.transform else {
            return Ok(None);
        };
        let from_page = to_page
            .try_inverse()
            .map_err(|_| WriteError::UnusableTransform)?;
        let mut matrix = *to_page;
        matrix.concat(transform).concat(&from_page);
        Ok(Some(matrix))
    }
}

/// An image that replaces another one.
#[derive(Debug, Clone, Copy)]
pub(crate) struct ImageReplacement {
    /// The image.
    pub(crate) image: ObjectRef<ImageXObject>,
    /// How it is placed.
    pub(crate) fit: ImageFit,
}

/// A change to the text of one object.
#[derive(Debug, Clone)]
pub(crate) struct TextEdit {
    /// The glyphs removed. An empty range only inserts.
    pub(crate) glyphs: Range<usize>,
    /// Whether the gap before those glyphs is removed too.
    pub(crate) removes_gap_before: bool,
    /// Whether the gap after them is.
    pub(crate) removes_gap_after: bool,
    /// The text shown instead.
    pub(crate) replacement: String,
    /// Draws what the font of the text cannot.
    pub(crate) fallback: Option<ObjectRef<EmbeddedFont>>,
    /// Whether the text after it stays where it is instead of following it.
    pub(crate) holds_position: bool,
}

/// A place between the character codes that an operator shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct CodeBoundary {
    /// The index among the strings and adjustments.
    pub(crate) item: usize,
    /// The bytes before it in that string.
    pub(crate) byte: usize,
}

impl CodeBoundary {
    /// Before everything.
    pub(crate) const START: Self = Self { item: 0, byte: 0 };
    /// After everything.
    pub(crate) const END: Self = Self {
        item: usize::MAX,
        byte: 0,
    };
}

/// One end of a cut through the text an operator shows.
#[derive(Debug, Clone, Copy)]
pub(crate) struct CutEnd {
    /// Its place among the codes.
    pub(crate) boundary: CodeBoundary,
    /// Its distance from the start of the text, in text space.
    pub(crate) offset: Point,
}

impl CutEnd {
    /// Before the glyph `index` of `text`.
    pub(crate) fn before(text: &TextObject, index: usize) -> Option<Self> {
        text.glyphs.get(index).map(|glyph| Self {
            boundary: CodeBoundary {
                item: glyph.item,
                byte: glyph.bytes.start,
            },
            offset: glyph.offset,
        })
    }

    /// After the glyph before `index` in `text`.
    pub(crate) fn after_previous(text: &TextObject, index: usize) -> Option<Self> {
        let glyph = text.glyphs.get(index.checked_sub(1)?)?;
        Some(Self {
            boundary: CodeBoundary {
                item: glyph.item,
                byte: glyph.bytes.end,
            },
            offset: glyph.end(),
        })
    }
}

/// The part of the shown text that an edit removes.
#[derive(Debug, Clone, Copy)]
pub(crate) struct TextCut {
    /// Where it starts.
    pub(crate) start: CutEnd,
    /// Where it ends.
    pub(crate) end: CutEnd,
}

impl TextEdit {
    /// The part of `text` this edit removes, or `None` when `text` has no such glyphs.
    pub(crate) fn cut(&self, text: &TextObject) -> Option<TextCut> {
        let Range { start, end } = self.glyphs;
        let previous_end = || CutEnd::after_previous(text, start);
        let glyph_start = || CutEnd::before(text, start);
        let cut_start = if self.removes_gap_before {
            previous_end().or_else(glyph_start)
        } else {
            glyph_start().or_else(previous_end)
        }?;

        let next_start = self
            .removes_gap_after
            .then(|| CutEnd::before(text, end))
            .flatten();
        let cut_end = match next_start {
            Some(next) => next,
            None if self.glyphs.is_empty() => cut_start,
            None => CutEnd::after_previous(text, end)?,
        };
        Some(TextCut {
            start: cut_start,
            end: cut_end,
        })
    }
}
