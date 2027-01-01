//! Recognizing pages that consist of a scan.

use pdf_content_stream::ContentStream;
use pdf_content_stream_operators::variants::PdfOperatorVariant as Operator;
use pdf_document::page::PdfPage;
use pdf_graphics::{Size, point::Point, rect::Rect};
use pdf_resources::resource::Resource;
use pdf_text_engine::FontSystem;

use crate::{
    content_reader::{ContentPart, ContentReader},
    page_object::{PageObject, PageObjectKind},
};

/// Points in an inch.
const POINTS_PER_INCH: f32 = 72.0;
/// The number of rows and of columns of points at which images are looked for.
const SAMPLES: u8 = 32;
/// The part of a page that the images of a scan cover at least. Margins can be cut off.
const LEAST_COVERAGE: f32 = 0.5;
/// How large an image is at least to tell the resolution, as a part of the largest one.
const LEAST_AREA: f32 = 0.5;
/// The resolution that recognition needs for text of a common size.
const LEAST_RESOLUTION: f32 = 300.0;
/// The resolution above which recognition only gets slower.
const HIGHEST_RESOLUTION: f32 = 600.0;
/// The longest edge of a page image for recognition, in pixels.
const LONGEST_EDGE: f32 = 8192.0;

/// What tells whether a page is a scan, and whether its text was recognized.
///
/// Forms on the page are included, annotations are not.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct PageScan {
    /// The part of the visible page that images cover, from 0 to 1.
    pub coverage: f32,
    /// The pixels per inch of the large images, those of the finest one; `None` without images.
    pub resolution: Option<f32>,
    /// Whether the page shows text that is not part of an image. Scans can have a stamped number
    /// or header.
    pub has_visible_text: bool,
    /// Whether the page has text that is invisible or below an image, as recognized text is.
    pub has_hidden_text: bool,
}

impl PageScan {
    /// Looks at what `content`, the parsed content of `page`, paints. Images are not decoded.
    #[must_use]
    pub fn read(page: &PdfPage, content: Option<&ContentStream>, fonts: &FontSystem) -> Self {
        let mut findings = ScanFindings::default();
        ContentReader::new(fonts, None, |part| findings.add(&part)).read_page(page, content);
        Self {
            coverage: page
                .page_bounds(None)
                .map_or(0.0, |visible| findings.coverage(visible.bounds())),
            resolution: findings.resolution(),
            has_visible_text: findings.has_visible_text,
            has_hidden_text: findings.has_hidden_text,
        }
    }

    /// Whether images cover most of the page, as those of a scan or a photograph do.
    #[must_use]
    pub fn is_scan(&self) -> bool {
        self.coverage >= LEAST_COVERAGE
    }

    /// Whether the page is a scan without any text.
    #[must_use]
    pub fn needs_recognition(&self) -> bool {
        self.is_scan() && !self.has_visible_text && !self.has_hidden_text
    }

    /// The pixels per point to draw the page with for recognizing its text, when its displayed size
    /// is `size` in points.
    ///
    /// This keeps the pixels of the scan between 300 and 600 DPI. Large pages get fewer, so that no
    /// edge is longer than 8192 pixels.
    #[must_use]
    pub fn recognition_scale(&self, size: Size) -> f32 {
        let resolution = self.resolution.unwrap_or(LEAST_RESOLUTION);
        let scale = resolution.clamp(LEAST_RESOLUTION, HIGHEST_RESOLUTION) / POINTS_PER_INCH;
        scale.min(LONGEST_EDGE / size.width.max(size.height))
    }
}

/// An image on a page.
struct ScannedImage {
    /// The visible part in page space.
    bounds: Rect,
    /// Its pixels per inch.
    resolution: Option<f32>,
}

impl ScannedImage {
    /// The area it covers.
    fn area(&self) -> f32 {
        self.bounds.width() * self.bounds.height()
    }
}

/// What was found on a page so far.
#[derive(Default)]
struct ScanFindings {
    /// The visible images.
    images: Vec<ScannedImage>,
    /// Whether there is text that can be seen.
    has_visible_text: bool,
    /// Whether there is other text.
    has_hidden_text: bool,
}

impl ScanFindings {
    /// Adds what `part` paints.
    fn add(&mut self, part: &ContentPart<'_>) {
        // From the top, so that the images above text are known.
        let mut covers = Vec::new();
        for object in part.objects.iter().rev() {
            let Some(bounds) = object.bounds else {
                continue;
            };
            match &object.kind {
                PageObjectKind::Image => {
                    covers.push(bounds);
                    self.images.push(ScannedImage {
                        bounds,
                        resolution: part.resolution(object),
                    });
                }
                PageObjectKind::Text(text) if !text.text().trim().is_empty() => {
                    let middle = Point::new(
                        (bounds.left + bounds.right) / 2.0,
                        (bounds.top + bounds.bottom) / 2.0,
                    );
                    let is_covered = covers.iter().any(|cover| cover.contains(middle));
                    let is_painted = object.kind.paint_mode().is_some();
                    if is_painted && !is_covered {
                        self.has_visible_text = true;
                    } else {
                        self.has_hidden_text = true;
                    }
                }
                _ => {}
            }
        }
    }

    /// The part of `visible` that the images cover. They can overlap, so points are counted.
    fn coverage(&self, visible: &Rect) -> f32 {
        let samples = f32::from(SAMPLES);
        let place = |start: f32, length: f32, index: u8| {
            start + length * (f32::from(index) + 0.5) / samples
        };
        let mut covered = 0.0;
        for row in 0..SAMPLES {
            let y = place(visible.top, visible.height(), row);
            for column in 0..SAMPLES {
                let point = Point::new(place(visible.left, visible.width(), column), y);
                if self.images.iter().any(|image| image.bounds.contains(point)) {
                    covered += 1.0;
                }
            }
        }
        covered / (samples * samples)
    }

    /// The resolution of the finest image that is not much smaller than the largest one.
    fn resolution(&self) -> Option<f32> {
        let largest = self.images.iter().map(ScannedImage::area);
        let largest = largest.reduce(f32::max)?;
        let large = self.images.iter();
        let large = large.filter(|image| image.area() >= largest * LEAST_AREA);
        large.filter_map(|image| image.resolution).reduce(f32::max)
    }
}

impl ContentPart<'_> {
    /// The pixels per inch of the image `object`.
    fn resolution(&self, object: &PageObject) -> Option<f32> {
        let pixels = self.pixels(object)?;
        // The image fills the unit square.
        let extent = object.transform.axis_scales();
        let across = pixels.width / extent.width;
        let down = pixels.height / extent.height;
        Some(across.max(down) * POINTS_PER_INCH).filter(|resolution| resolution.is_finite())
    }

    /// The width and height in pixels of the image `object`.
    fn pixels(&self, object: &PageObject) -> Option<Size> {
        let size = match self.operators.get(object.operators.start)? {
            Operator::InvokeXObject { name } => match self.resources.xobject(name)?.as_ref() {
                Resource::Image(image) => image.size(),
                _ => return None,
            },
            Operator::InlineImage(image) => image.size(),
            _ => return None,
        };
        Some(Size::new(
            num_traits::cast(size.right)?,
            num_traits::cast(size.bottom)?,
        ))
    }
}
