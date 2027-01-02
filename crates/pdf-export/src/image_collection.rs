//! The images of a document.

use std::{collections::HashMap, sync::Arc};

use pdf_content_stream_operators::variants::PdfOperatorVariant as Operator;
use pdf_graphics::{point::Point, rect::Rect, transform::Transform};
use pdf_image::InlineImage;
use pdf_page_content::{PageContent, PageObject};
use pdf_resources::{image_xobject::ImageXObject, resource::Resource, resources::Resources};

use crate::{
    document_block::PlacedImage,
    exported_image::{ExportedImage, ImageFormat, ImageTurn},
    page_space::PageSpace,
};

/// The smallest side of an image, in points. Smaller ones are dots and parts of lines.
const SMALLEST_SIDE: f32 = 4.0;

/// Images that are written once, however often pages show them.
#[derive(Default)]
pub(crate) struct ImageCollection {
    /// The files.
    pub(crate) files: Vec<ExportedImage>,
    /// How many images cannot be decoded.
    pub(crate) unreadable: usize,
    /// The images seen so far.
    seen: HashMap<ImageKey, SeenImage>,
}

/// What tells images apart: where they are in memory, and how they are turned.
type ImageKey = (*const ImageXObject, ImageTurn);

/// An image that a page showed.
struct SeenImage {
    /// The index of its file, if it can be decoded.
    file: Option<usize>,
    /// Keeps the image, so that no other one takes its place in memory.
    _image: Arc<ImageXObject>,
}

impl ImageCollection {
    /// Adds the image that `object` of `content` shows with `resources`; `None` when it is tiny or
    /// cannot be decoded.
    pub(crate) fn add(
        &mut self,
        object: &PageObject,
        content: &PageContent,
        resources: &Resources,
        space: &PageSpace,
    ) -> Option<PlacedImage> {
        let to_display = space.from_page.post_concatenated(&object.transform);
        let size = to_display.map_rect(&Rect::UNIT_RECT).normalized().size();
        // Comparing this way leaves out sizes that are not a number.
        let is_large = size.width >= SMALLEST_SIDE && size.height >= SMALLEST_SIDE;
        if !is_large || !size.width.is_finite() || !size.height.is_finite() {
            return None;
        }
        let turn = ImageTurn::displayed_by(&to_display);
        let image = match content.stream.operators.get(object.operators.start)? {
            Operator::InvokeXObject { name } => match resources.xobject(name)?.as_ref() {
                Resource::Image(image) => self.add_external(image, turn),
                _ => self.add_file(None),
            },
            Operator::InlineImage(image) => self.add_file(inline_file(image, resources, turn)),
            _ => None,
        };
        Some(PlacedImage {
            image: image?,
            size,
            description: None,
        })
    }

    /// Adds `image`, unless it is there already, and returns the index of its file.
    fn add_external(&mut self, image: &Arc<ImageXObject>, turn: ImageTurn) -> Option<usize> {
        let key = (Arc::as_ptr(image), turn);
        if let Some(seen) = self.seen.get(&key) {
            return seen.file;
        }
        let stored = image.jpeg_file().filter(|_| turn == ImageTurn::default());
        let file = match stored {
            Some(data) => Some(ExportedImage {
                format: ImageFormat::Jpeg,
                data,
            }),
            None => {
                let decoded = image.decode().ok().flatten();
                decoded.and_then(|decoded| turn.png_file(&decoded))
            }
        };
        let file = self.add_file(file);
        self.seen.insert(
            key,
            SeenImage {
                file,
                _image: Arc::clone(image),
            },
        );
        file
    }

    /// Adds `file`, or counts an image that cannot be decoded.
    fn add_file(&mut self, file: Option<ExportedImage>) -> Option<usize> {
        let Some(file) = file else {
            self.unreadable = self.unreadable.saturating_add(1);
            return None;
        };
        self.files.push(file);
        self.files.len().checked_sub(1)
    }
}

impl ImageTurn {
    /// How an image is turned whose unit square `to_display` maps to the displayed page. Other
    /// angles become the nearest quarter turn.
    fn displayed_by(to_display: &Transform) -> Self {
        let linear = to_display.linear();
        let along_rows = linear.map_point(Point::new(1.0, 0.0));
        // The first row of an image is at the top of the unit square.
        let along_columns = linear.map_point(Point::new(0.0, -1.0));
        let is_transposed = along_rows.y.abs() > along_rows.x.abs();
        let (columns, rows) = if is_transposed {
            (along_rows.y, along_columns.x)
        } else {
            (along_rows.x, along_columns.y)
        };
        Self {
            is_transposed,
            reverses_columns: columns < 0.0,
            reverses_rows: rows < 0.0,
        }
    }
}

/// Decodes `image`, which is drawn with `resources`.
fn inline_file(
    image: &InlineImage,
    resources: &Resources,
    turn: ImageTurn,
) -> Option<ExportedImage> {
    let image = image.resolve(|name| resources.color_space(name)).ok()??;
    turn.png_file(&image.decode(None).ok()?)
}
