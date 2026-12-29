//! Where content is on a page.

use pdf_graphics::{rect::Rect, transform::Transform};
use pdf_resources::form::FormXObject;

use crate::{
    graphics_state::{ClipBounds, ColorSource},
    page_object::PageObject,
};

/// Where the content of a page or form XObject is, and what it inherits from the content around
/// it.
#[derive(Debug, Clone, Copy)]
pub struct ContentPlace {
    /// Maps the user space it starts in to page space.
    pub transform: Transform,
    /// Whether it starts with the black that a page does, for filling and stroking.
    pub starts_black: bool,
    /// Bounds of where it can be seen; `None` when nothing restricts it.
    pub(crate) clip: Option<ClipBounds>,
}

impl Default for ContentPlace {
    /// The place of the content of a page.
    fn default() -> Self {
        Self {
            transform: Transform::identity(),
            starts_black: true,
            clip: None,
        }
    }
}

impl ContentPlace {
    /// The place of the content of a page that can be seen within `visible`.
    pub(crate) fn within(visible: Rect) -> Self {
        Self {
            clip: Some(ClipBounds::Inside(visible)),
            ..Self::default()
        }
    }

    /// The place of `form`, which `object` in this one paints.
    pub(crate) fn of_form(&self, object: &PageObject, form: &FormXObject) -> Self {
        // The bounds of the object are those of its box inside the clip. Without a box they are
        // not known.
        let clip = match form.attributes.bbox {
            Some(_) => Some(object.bounds.map_or(ClipBounds::Empty, ClipBounds::Inside)),
            None => self.clip,
        };
        let unset = ColorSource::default();
        Self {
            transform: object.transform.post_concatenated(&form.attributes.matrix),
            starts_black: self.starts_black && object.fill == unset && object.stroke == unset,
            clip,
        }
    }

    /// Whether nothing in it can be seen.
    pub(crate) fn is_hidden(&self) -> bool {
        matches!(self.clip, Some(ClipBounds::Empty))
    }
}
