//! The objects of a page.

use std::ops::Range;

use pdf_graphics::{PaintMode, quad::Quad, rect::Rect, transform::Transform};

use crate::{graphics_state::ColorSource, text_object::TextObject};

/// Identifies an object by its position in the drawing order of the page.
///
/// It is only valid for the content it was read from: changing the page can renumber objects.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PageObjectId(pub usize);

/// Something a page paints.
#[derive(Clone)]
pub struct PageObject {
    /// The identity.
    pub id: PageObjectId,
    /// What is painted.
    pub kind: PageObjectKind,
    /// The operators that paint it. Text is one operator, a path those that construct and
    /// paint it.
    pub operators: Range<usize>,
    /// The visible part in page space, as far as rectangles tell; `None` when nothing of it can
    /// be seen or its extent is unknown.
    pub bounds: Option<Rect>,
    /// The bounds of the clip it is painted in, in page space; `None` when nothing restricts it.
    pub clip: Option<Rect>,
    /// Maps the user space it is painted in to page space.
    pub transform: Transform,
    /// The group that holds nothing else, if there is one.
    pub scope: Option<ObjectScope>,
    /// The index of the innermost marked content around it among that of its content stream.
    pub mark: Option<usize>,
    /// What set the color it is filled with.
    pub fill: ColorSource,
    /// What set the color it is stroked with.
    pub stroke: ColorSource,
}

impl PageObject {
    /// The size its text appears at on the page, in points; `None` for other objects.
    #[must_use]
    pub fn font_size(&self) -> Option<f32> {
        let text_to_page = self.text_to_page()?;
        Some(self.text()?.parameters.font_size.abs() * text_to_page.axis_scales().height)
    }

    /// The text it shows; `None` for other objects.
    #[must_use]
    pub fn text(&self) -> Option<&TextObject> {
        match &self.kind {
            PageObjectKind::Text(text) => Some(text),
            _ => None,
        }
    }

    /// The area in page space of those of its glyphs with the indices `glyphs`.
    pub(crate) fn glyph_area(&self, glyphs: impl Iterator<Item = usize>) -> Option<Quad> {
        let text = self.text()?;
        let cells = glyphs.filter_map(|glyph| text.glyphs.get(glyph).map(|glyph| glyph.cell));
        let cell = cells.reduce(|area, cell| area.union(&cell))?;
        Some(Quad::from(cell).transformed(&self.text_to_page()?))
    }

    /// Maps the space that the glyphs of its text are placed in to page space.
    #[must_use]
    pub fn text_to_page(&self) -> Option<Transform> {
        let start = &self.text()?.start;
        Some(self.transform.post_concatenated(&start.matrix))
    }
}

/// What an object is.
#[derive(Clone)]
pub enum PageObjectKind {
    /// Text shown by one operator.
    Text(Box<TextObject>),
    /// A path that is filled or stroked.
    Path(PathObject),
    /// An image XObject or an inline image.
    Image,
    /// A form XObject.
    Form,
    /// A shading painted over the current clip.
    Shading,
}

impl PageObjectKind {
    /// A lower-case word for the kind.
    #[must_use]
    pub fn name(&self) -> &'static str {
        match self {
            Self::Text(_) => "text",
            Self::Path(_) => "path",
            Self::Image => "image",
            Self::Form => "form",
            Self::Shading => "shading",
        }
    }

    /// How a path or text is painted; `None` for invisible text and other objects.
    #[must_use]
    pub fn paint_mode(&self) -> Option<PaintMode> {
        match self {
            Self::Text(text) => text.rendering_mode.paint_mode(),
            Self::Path(path) => Some(path.paint_mode),
            _ => None,
        }
    }
}

/// How a path is used.
#[derive(Debug, Clone, Copy)]
pub struct PathObject {
    /// Whether its interior, its outline or both are painted.
    pub paint_mode: PaintMode,
    /// Whether it also restricts what is painted after it.
    pub clips: bool,
}

/// The outermost pair of `q` and `Q` around an object that holds no other one. What is set up in
/// it, such as a clip, belongs to the object alone.
#[derive(Debug, Clone, Copy)]
pub struct ObjectScope {
    /// The operator that saves the graphics state.
    pub save: usize,
    /// Maps user space at that operator to page space.
    pub transform: Transform,
}
