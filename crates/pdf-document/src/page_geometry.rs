//! The bounds and rotation of a page.

use pdf_graphics::{DisplayedBox, QuarterTurn, rect::Rect, size::Size};
use pdf_object_reader::{FromPdfObject, ObjectAccess, ObjectContext, ReadResult};
use pdf_object_writer::{DictionaryEncoder, ObjectWriteResult, ToPdfEntries};

/// The inheritable bounds and rotation of a page or page-tree node.
///
/// An attribute is `None` when the file does not define it.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct PageGeometry {
    /// `/MediaBox` attribute which defines the page boundaries.
    pub media_box: Option<Rect>,
    /// `/CropBox` attribute which defines the visible page bounds.
    pub crop_box: Option<Rect>,
    /// `/Rotate` attribute which defines the displayed rotation.
    pub rotation: Option<QuarterTurn>,
}

impl PageGeometry {
    /// The entries that hold the attributes, for copying them as they are written.
    pub const KEYS: [&[u8]; 3] = [b"MediaBox", b"CropBox", b"Rotate"];

    /// US Letter bounds in points, used when a page has no usable box.
    pub const LETTER: Rect = Rect::new(Size::LETTER.width, Size::LETTER.height);

    /// Fills in the attributes missing here with those of `parent`.
    #[must_use]
    pub fn under(self, parent: &Self) -> Self {
        Self {
            media_box: self.media_box.or(parent.media_box),
            crop_box: self.crop_box.or(parent.crop_box),
            rotation: self.rotation.or(parent.rotation),
        }
    }

    /// Returns the MediaBox with normalized edges, or `None` when it is missing or does not
    /// give positive, finite bounds.
    pub fn usable_media_box(&self) -> Option<Rect> {
        self.media_box
            .map(|media_box| media_box.normalized())
            .filter(|media_box| media_box.is_valid())
    }

    /// Returns the usable MediaBox, or the bounds of US Letter when there is none.
    pub fn media_bounds(&self) -> Rect {
        self.usable_media_box().unwrap_or(Self::LETTER)
    }

    /// Resolves the visible box with normalized edges.
    ///
    /// An empty MediaBox is ignored, a missing or empty one bounds the CropBox as US
    /// Letter would, and a CropBox that does not overlap it yields the MediaBox.
    /// Returns `None` when neither box gives positive, finite bounds.
    pub fn visible_box(&self) -> Option<Rect> {
        let media_box = self.usable_media_box();
        self.crop_box
            .and_then(|crop_box| crop_box.intersection(&media_box.unwrap_or(Self::LETTER)))
            .or(media_box)
    }

    /// Resolves the box a page is displayed with: the visible box, or US Letter when there is
    /// none, turned by the rotation.
    pub fn displayed_box(&self) -> Option<DisplayedBox> {
        DisplayedBox::new(
            self.visible_box().unwrap_or(Self::LETTER),
            self.rotation.unwrap_or_default(),
        )
    }
}

/// Reads the attributes that a page or `/Pages` node defines itself.
impl FromPdfObject for PageGeometry {
    fn from_pdf_object(context: ObjectContext<'_, impl ObjectAccess + ?Sized>) -> ReadResult<Self> {
        let mut context = context.dictionary()?;
        Ok(Self {
            media_box: context.lenient(b"MediaBox"),
            crop_box: context.lenient(b"CropBox"),
            rotation: context.optional(b"Rotate")?,
        })
    }
}

/// Writes the attributes that are defined, for the dictionary of a page or `/Pages` node.
impl ToPdfEntries for PageGeometry {
    fn describe(&self, dictionary: &mut DictionaryEncoder<'_>) -> ObjectWriteResult<()> {
        dictionary.optional(b"MediaBox", self.media_box)?;
        dictionary.optional(b"CropBox", self.crop_box)?;
        dictionary.optional(b"Rotate", self.rotation)
    }
}
