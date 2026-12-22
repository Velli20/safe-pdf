//! High-level PDF document builder for creating multi-page documents from scratch.

use std::io::Write;

use pdf_content_stream_operators::{PdfTextItem, variants::PdfOperatorVariant};
use pdf_font::Standard14Font;
use pdf_graphics::{LineCap, LineJoin, TextRenderingMode, transform::Transform};
use pdf_object_reader::{
    dictionary::Dictionary, object_id::ObjectId, object_variant::ObjectVariant,
    pdf_array::PdfArray, pdf_name::PdfName, pdf_string::PdfString, string_kind::StringKind,
    text_string, version::Version,
};

use crate::content_writer::ContentBuilder;
use crate::document_writer::{PdfWriter, WriterOptions};
use crate::error::WriteError;
use crate::image_encoder::{EncodedImage, JpegColorSpace};

/// Standard or custom PDF page dimensions in points (1 pt = 1/72 inch).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PageSize {
    /// Page width in PDF points.
    pub width: f32,
    /// Page height in PDF points.
    pub height: f32,
}

impl PageSize {
    /// ISO A4 portrait (`595.28 x 841.89` pt).
    pub const A4: Self = Self::new(595.28, 841.89);
    /// US Letter portrait (`612 x 792` pt).
    pub const LETTER: Self = Self::new(612.0, 792.0);
    /// US Legal portrait (`612 x 1008` pt).
    pub const LEGAL: Self = Self::new(612.0, 1008.0);
    /// ISO A3 portrait (`841.89 x 1190.55` pt).
    pub const A3: Self = Self::new(841.89, 1190.55);
    /// ISO A5 portrait (`419.53 x 595.28` pt).
    pub const A5: Self = Self::new(419.53, 595.28);

    /// Creates a custom page size in PDF points.
    #[must_use]
    pub const fn new(width: f32, height: f32) -> Self {
        Self { width, height }
    }

    /// Returns this page size rotated to landscape orientation (swapping width and height).
    #[must_use]
    pub const fn landscape(self) -> Self {
        Self {
            width: self.height,
            height: self.width,
        }
    }
}

/// Document-level metadata written into the trailer `/Info` dictionary.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DocumentInfo {
    /// Document title (`/Title`).
    pub title: Option<String>,
    /// Document author (`/Author`).
    pub author: Option<String>,
    /// Document subject (`/Subject`).
    pub subject: Option<String>,
    /// Keywords associated with the document (`/Keywords`).
    pub keywords: Option<String>,
    /// Application that created the original document (`/Creator`).
    pub creator: Option<String>,
    /// Application that produced the PDF (`/Producer`).
    pub producer: Option<String>,
    /// Creation date string (`/CreationDate`), typically `D:YYYYMMDDHHmmSSOHH'mm'`.
    pub creation_date: Option<String>,
    /// Modification date string (`/ModDate`), typically `D:YYYYMMDDHHmmSSOHH'mm'`.
    pub mod_date: Option<String>,
}

impl DocumentInfo {
    fn to_dictionary(&self) -> Option<Dictionary> {
        let mut dict = Dictionary::default();
        insert_text_string(&mut dict, b"Title", self.title.as_deref());
        insert_text_string(&mut dict, b"Author", self.author.as_deref());
        insert_text_string(&mut dict, b"Subject", self.subject.as_deref());
        insert_text_string(&mut dict, b"Keywords", self.keywords.as_deref());
        insert_text_string(&mut dict, b"Creator", self.creator.as_deref());
        insert_text_string(&mut dict, b"Producer", self.producer.as_deref());
        insert_text_string(&mut dict, b"CreationDate", self.creation_date.as_deref());
        insert_text_string(&mut dict, b"ModDate", self.mod_date.as_deref());
        (!dict.is_empty()).then_some(dict)
    }
}

fn insert_text_string(dict: &mut Dictionary, key: &[u8], value: Option<&str>) {
    if let Some(text) = value {
        let encoded = text_string::encode(text);
        let kind = if encoded.starts_with(&[0xFE, 0xFF]) {
            StringKind::Hexadecimal
        } else {
            StringKind::Literal
        };
        dict.insert(key, PdfString::from(encoded, kind));
    }
}

/// Typed handle to a font registered in a [`DocumentBuilder`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct FontId(pub(crate) usize);

impl FontId {
    /// Returns the PDF resource name for this font (e.g., `F1`, `F2`).
    pub(crate) fn resource_name(self) -> PdfName {
        let ordinal = self.0.saturating_add(1);
        PdfName::from_bytes(format!("F{ordinal}").as_bytes())
    }
}

/// Typed handle to an image XObject registered in a [`DocumentBuilder`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ImageId(pub(crate) usize);

impl ImageId {
    /// Returns the PDF resource name for this image (e.g., `Im1`, `Im2`).
    pub(crate) fn resource_name(self) -> PdfName {
        let ordinal = self.0.saturating_add(1);
        PdfName::from_bytes(format!("Im{ordinal}").as_bytes())
    }
}

/// Builder for a single page's content stream and page-level attributes.
#[derive(Debug, Clone)]
pub struct PageBuilder {
    size: PageSize,
    crop_box: Option<[f32; 4]>,
    rotation: Option<i32>,
    content: ContentBuilder,
}

impl PageBuilder {
    fn new(size: PageSize) -> Self {
        Self {
            size,
            crop_box: None,
            rotation: None,
            content: ContentBuilder::new(),
        }
    }

    /// Returns a shared reference to the underlying [`ContentBuilder`].
    #[must_use]
    pub fn content(&self) -> &ContentBuilder {
        &self.content
    }

    /// Returns a mutable reference to the underlying [`ContentBuilder`].
    pub fn content_mut(&mut self) -> &mut ContentBuilder {
        &mut self.content
    }

    /// Sets the page `/CropBox` rectangle (`[llx, lly, urx, ury]`).
    pub fn set_crop_box(&mut self, llx: f32, lly: f32, urx: f32, ury: f32) -> &mut Self {
        self.crop_box = Some([llx, lly, urx, ury]);
        self
    }

    /// Sets the clockwise page `/Rotate` angle in degrees (typically a multiple of 90).
    pub fn set_rotation(&mut self, degrees: i32) -> &mut Self {
        self.rotation = Some(degrees);
        self
    }

    // -- Delegated ContentBuilder methods -------------------------------------

    /// Pushes the current graphics state (`q`).
    pub fn save_state(&mut self) -> &mut Self {
        self.content.save_state();
        self
    }

    /// Pops the most recently saved graphics state (`Q`).
    pub fn restore_state(&mut self) -> &mut Self {
        self.content.restore_state();
        self
    }

    /// Concatenates `matrix` with the current transformation matrix (`cm`).
    pub fn concat_matrix(&mut self, matrix: Transform) -> &mut Self {
        self.content.concat_matrix(matrix);
        self
    }

    /// Sets the stroke line width (`w`).
    pub fn set_line_width(&mut self, width: f32) -> &mut Self {
        self.content.set_line_width(width);
        self
    }

    /// Sets the line cap style (`J`).
    pub fn set_line_cap(&mut self, style: LineCap) -> &mut Self {
        self.content.set_line_cap(style);
        self
    }

    /// Sets the line join style (`j`).
    pub fn set_line_join(&mut self, style: LineJoin) -> &mut Self {
        self.content.set_line_join(style);
        self
    }

    /// Sets the miter limit (`M`).
    pub fn set_miter_limit(&mut self, limit: f32) -> &mut Self {
        self.content.set_miter_limit(limit);
        self
    }

    /// Sets the dash pattern (`d`).
    pub fn set_dash(&mut self, array: impl Into<Vec<f32>>, phase: f32) -> &mut Self {
        self.content.set_dash(array, phase);
        self
    }

    /// Sets the fill color in `DeviceRGB` (`rg`).
    pub fn set_fill_rgb(&mut self, r: f32, g: f32, b: f32) -> &mut Self {
        self.content.set_fill_rgb(r, g, b);
        self
    }

    /// Sets the stroke color in `DeviceRGB` (`RG`).
    pub fn set_stroke_rgb(&mut self, r: f32, g: f32, b: f32) -> &mut Self {
        self.content.set_stroke_rgb(r, g, b);
        self
    }

    /// Sets the fill color in `DeviceGray` (`g`).
    pub fn set_fill_gray(&mut self, gray: f32) -> &mut Self {
        self.content.set_fill_gray(gray);
        self
    }

    /// Sets the stroke color in `DeviceGray` (`G`).
    pub fn set_stroke_gray(&mut self, gray: f32) -> &mut Self {
        self.content.set_stroke_gray(gray);
        self
    }

    /// Sets the fill color in `DeviceCMYK` (`k`).
    pub fn set_fill_cmyk(&mut self, c: f32, m: f32, y: f32, k: f32) -> &mut Self {
        self.content.set_fill_cmyk(c, m, y, k);
        self
    }

    /// Sets the stroke color in `DeviceCMYK` (`K`).
    pub fn set_stroke_cmyk(&mut self, c: f32, m: f32, y: f32, k: f32) -> &mut Self {
        self.content.set_stroke_cmyk(c, m, y, k);
        self
    }

    /// Moves to `(x, y)` (`m`).
    pub fn move_to(&mut self, x: f32, y: f32) -> &mut Self {
        self.content.move_to(x, y);
        self
    }

    /// Appends a line segment to `(x, y)` (`l`).
    pub fn line_to(&mut self, x: f32, y: f32) -> &mut Self {
        self.content.line_to(x, y);
        self
    }

    /// Appends a cubic Bézier curve (`c`).
    pub fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x3: f32, y3: f32) -> &mut Self {
        self.content.curve_to(x1, y1, x2, y2, x3, y3);
        self
    }

    /// Appends a rectangle subpath (`re`).
    pub fn rectangle(&mut self, x: f32, y: f32, width: f32, height: f32) -> &mut Self {
        self.content.rectangle(x, y, width, height);
        self
    }

    /// Closes the current subpath (`h`).
    pub fn close_path(&mut self) -> &mut Self {
        self.content.close_path();
        self
    }

    /// Strokes the current path (`S`).
    pub fn stroke(&mut self) -> &mut Self {
        self.content.stroke();
        self
    }

    /// Closes and strokes the current path (`s`).
    pub fn close_and_stroke(&mut self) -> &mut Self {
        self.content.close_and_stroke();
        self
    }

    /// Fills the current path (`f`).
    pub fn fill(&mut self) -> &mut Self {
        self.content.fill();
        self
    }

    /// Fills the current path with the even-odd rule (`f*`).
    pub fn fill_even_odd(&mut self) -> &mut Self {
        self.content.fill_even_odd();
        self
    }

    /// Fills and strokes the current path (`B`).
    pub fn fill_and_stroke(&mut self) -> &mut Self {
        self.content.fill_and_stroke();
        self
    }

    /// Clips to the current path (`W`).
    pub fn clip(&mut self) -> &mut Self {
        self.content.clip();
        self
    }

    /// Ends the current path without painting (`n`).
    pub fn end_path(&mut self) -> &mut Self {
        self.content.end_path();
        self
    }

    /// Begins a text object (`BT`).
    pub fn begin_text(&mut self) -> &mut Self {
        self.content.begin_text();
        self
    }

    /// Ends a text object (`ET`).
    pub fn end_text(&mut self) -> &mut Self {
        self.content.end_text();
        self
    }

    /// Sets the active font and size (`Tf`).
    pub fn set_font(&mut self, font: FontId, size: f32) -> &mut Self {
        self.content.set_font(font, size);
        self
    }

    /// Moves the text position (`Td`).
    pub fn move_text(&mut self, tx: f32, ty: f32) -> &mut Self {
        self.content.move_text(tx, ty);
        self
    }

    /// Sets the text matrix (`Tm`).
    pub fn set_text_matrix(&mut self, matrix: Transform) -> &mut Self {
        self.content.set_text_matrix(matrix);
        self
    }

    /// Sets the text leading (`TL`).
    pub fn set_leading(&mut self, leading: f32) -> &mut Self {
        self.content.set_leading(leading);
        self
    }

    /// Moves to the next line (`T*`).
    pub fn next_line(&mut self) -> &mut Self {
        self.content.next_line();
        self
    }

    /// Shows `WinAnsiEncoding`-encoded text (`Tj`).
    pub fn show_text(&mut self, text: &str) -> &mut Self {
        self.content.show_text(text);
        self
    }

    /// Shows raw pre-encoded text bytes (`Tj`).
    pub fn show_text_raw(&mut self, bytes: Vec<u8>) -> &mut Self {
        self.content.show_text_raw(bytes);
        self
    }

    /// Shows a text array with optional positioning adjustments (`TJ`).
    pub fn show_text_array(&mut self, elements: Vec<PdfTextItem>) -> &mut Self {
        self.content.show_text_array(elements);
        self
    }

    /// Sets character spacing (`Tc`).
    pub fn set_char_spacing(&mut self, spacing: f32) -> &mut Self {
        self.content.set_char_spacing(spacing);
        self
    }

    /// Sets word spacing (`Tw`).
    pub fn set_word_spacing(&mut self, spacing: f32) -> &mut Self {
        self.content.set_word_spacing(spacing);
        self
    }

    /// Sets the text rendering mode (`Tr`).
    pub fn set_text_rendering_mode(&mut self, mode: TextRenderingMode) -> &mut Self {
        self.content.set_text_rendering_mode(mode);
        self
    }

    /// Draws an embedded image XObject at `(x, y)` with size `(width, height)`.
    pub fn draw_image(
        &mut self,
        image: ImageId,
        x: f32,
        y: f32,
        width: f32,
        height: f32,
    ) -> &mut Self {
        self.content.draw_image(image, x, y, width, height);
        self
    }

    /// Appends a raw content stream operator.
    pub fn push_operator(&mut self, op: PdfOperatorVariant) -> &mut Self {
        self.content.push(op);
        self
    }
}

/// High-level builder for creating complete PDF documents with pages, fonts, images, and metadata.
#[derive(Debug, Default)]
pub struct DocumentBuilder {
    options: WriterOptions,
    info: Option<DocumentInfo>,
    fonts: Vec<Standard14Font>,
    images: Vec<EncodedImage>,
    pages: Vec<PageBuilder>,
}

impl DocumentBuilder {
    /// Creates a new document builder with default [`WriterOptions`].
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Creates a new document builder with explicit [`WriterOptions`].
    #[must_use]
    pub fn with_options(options: WriterOptions) -> Self {
        Self {
            options,
            ..Self::default()
        }
    }

    /// Sets document metadata written to the trailer `/Info` dictionary.
    pub fn set_info(&mut self, info: DocumentInfo) -> &mut Self {
        self.info = Some(info);
        self
    }

    /// Sets the PDF header version.
    pub fn set_version(&mut self, version: Version) -> &mut Self {
        self.options.version = version;
        self
    }

    /// Controls whether decoded streams are compressed with `FlateDecode`.
    pub fn set_compress_streams(&mut self, compress: bool) -> &mut Self {
        self.options.compress_streams = compress;
        self
    }

    /// Registers one of the PDF Standard 14 fonts and returns its typed [`FontId`].
    ///
    /// Calling this method multiple times with the same [`Standard14Font`] returns the
    /// existing handle without creating duplicate font objects.
    pub fn add_standard_font(&mut self, font: Standard14Font) -> FontId {
        if let Some(existing) = self.fonts.iter().position(|&f| f == font) {
            return FontId(existing);
        }
        let id = FontId(self.fonts.len());
        self.fonts.push(font);
        id
    }

    /// Registers an 8-bpc `DeviceRGB` image (`width * height * 3` bytes).
    pub fn add_image_rgb(
        &mut self,
        width: u32,
        height: u32,
        rgb: &[u8],
    ) -> Result<ImageId, WriteError> {
        let encoded = EncodedImage::from_rgb(width, height, rgb)?;
        Ok(self.push_image(encoded))
    }

    /// Registers an 8-bpc RGBA image (`width * height * 4` bytes), splitting the alpha
    /// channel into a `/SMask` stream.
    pub fn add_image_rgba(
        &mut self,
        width: u32,
        height: u32,
        rgba: &[u8],
    ) -> Result<ImageId, WriteError> {
        let encoded = EncodedImage::from_rgba(width, height, rgba)?;
        Ok(self.push_image(encoded))
    }

    /// Registers an 8-bpc `DeviceGray` image (`width * height` bytes).
    pub fn add_image_gray(
        &mut self,
        width: u32,
        height: u32,
        gray: &[u8],
    ) -> Result<ImageId, WriteError> {
        let encoded = EncodedImage::from_gray(width, height, gray)?;
        Ok(self.push_image(encoded))
    }

    /// Registers a raw JPEG image for passthrough embedding (`/Filter /DCTDecode`).
    pub fn add_image_jpeg(
        &mut self,
        width: u32,
        height: u32,
        color_space: JpegColorSpace,
        jpeg_bytes: Vec<u8>,
    ) -> Result<ImageId, WriteError> {
        let encoded = EncodedImage::from_jpeg(width, height, color_space, jpeg_bytes)?;
        Ok(self.push_image(encoded))
    }

    /// Appends a new page of `size` and populates it via the `build` callback.
    pub fn add_page(&mut self, size: PageSize, build: impl FnOnce(&mut PageBuilder)) -> &mut Self {
        let mut page = PageBuilder::new(size);
        build(&mut page);
        self.pages.push(page);
        self
    }

    /// Serializes the complete PDF document into a `Vec<u8>`.
    pub fn finish(self) -> Result<Vec<u8>, WriteError> {
        self.write_to(Vec::new())
    }

    /// Serializes the complete PDF document into `writer` and returns it.
    pub fn write_to<W: Write>(self, writer: W) -> Result<W, WriteError> {
        let mut pdf = PdfWriter::new(writer, self.options)?;

        let catalog_id = pdf.alloc_id()?;
        let pages_id = pdf.alloc_id()?;

        let mut font_ids = Vec::with_capacity(self.fonts.len());
        for &font in &self.fonts {
            let id = pdf.alloc_id()?;
            let font_dict = standard_font_dictionary(font);
            pdf.write_object(id, &ObjectVariant::Dictionary(font_dict))?;
            font_ids.push(id);
        }

        let mut image_ids = Vec::with_capacity(self.images.len());
        for image in &self.images {
            let image_id = pdf.alloc_id()?;
            let smask_id = if image.has_smask() {
                Some(pdf.alloc_id()?)
            } else {
                None
            };
            let (image_stream, smask_stream) = image.to_stream_objects(image_id, smask_id)?;
            if let (Some(mask_id), Some(mask_stream)) = (smask_id, smask_stream) {
                pdf.write_object(mask_id, &ObjectVariant::Stream(mask_stream))?;
            }
            pdf.write_object(image_id, &ObjectVariant::Stream(image_stream))?;
            image_ids.push(image_id);
        }

        let mut page_refs = Vec::with_capacity(self.pages.len());
        for page in &self.pages {
            let page_id = pdf.alloc_id()?;
            let content_id = pdf.alloc_id()?;

            let content_bytes = page.content.encode()?;
            pdf.write_stream(content_id, Dictionary::default(), &content_bytes)?;

            let resources = build_page_resources(&page.content, &font_ids, &image_ids)?;

            let mut page_dict = Dictionary::from_entries([
                (b"Type".as_slice(), ObjectVariant::name_from_bytes(b"Page")),
                (b"Parent".as_slice(), ObjectVariant::Reference(pages_id)),
                (
                    b"MediaBox".as_slice(),
                    rect_array([0.0, 0.0, page.size.width, page.size.height]),
                ),
                (
                    b"Resources".as_slice(),
                    ObjectVariant::Dictionary(resources),
                ),
                (b"Contents".as_slice(), ObjectVariant::Reference(content_id)),
            ]);
            if let Some(crop_box) = page.crop_box {
                page_dict.insert(b"CropBox", rect_array(crop_box));
            }
            if let Some(rotation) = page.rotation {
                page_dict.insert(b"Rotate", ObjectVariant::Integer(i64::from(rotation)));
            }

            pdf.write_object(page_id, &ObjectVariant::Dictionary(page_dict))?;
            page_refs.push(ObjectVariant::Reference(page_id));
        }

        let page_count = i64::try_from(page_refs.len())
            .map_err(|_| WriteError::ValueOverflow("page count exceeds i64::MAX"))?;
        let pages_dict = Dictionary::from_entries([
            (b"Type".as_slice(), ObjectVariant::name_from_bytes(b"Pages")),
            (
                b"Kids".as_slice(),
                ObjectVariant::Array(PdfArray::new(page_refs)),
            ),
            (b"Count".as_slice(), ObjectVariant::Integer(page_count)),
        ]);
        pdf.write_object(pages_id, &ObjectVariant::Dictionary(pages_dict))?;

        let catalog_dict = Dictionary::from_entries([
            (
                b"Type".as_slice(),
                ObjectVariant::name_from_bytes(b"Catalog"),
            ),
            (b"Pages".as_slice(), ObjectVariant::Reference(pages_id)),
        ]);
        pdf.write_object(catalog_id, &ObjectVariant::Dictionary(catalog_dict))?;

        let mut trailer =
            Dictionary::from_entries([(b"Root".as_slice(), ObjectVariant::Reference(catalog_id))]);
        if let Some(info_dict) = self.info.as_ref().and_then(DocumentInfo::to_dictionary) {
            let info_id = pdf.alloc_id()?;
            pdf.write_object(info_id, &ObjectVariant::Dictionary(info_dict))?;
            trailer.insert(b"Info", ObjectVariant::Reference(info_id));
        }

        pdf.finish(trailer)
    }

    fn push_image(&mut self, image: EncodedImage) -> ImageId {
        let id = ImageId(self.images.len());
        self.images.push(image);
        id
    }
}

fn standard_font_dictionary(font: Standard14Font) -> Dictionary {
    let base_font = font.to_string();
    let mut dict = Dictionary::from_entries([
        (b"Type".as_slice(), ObjectVariant::name_from_bytes(b"Font")),
        (
            b"Subtype".as_slice(),
            ObjectVariant::name_from_bytes(b"Type1"),
        ),
        (
            b"BaseFont".as_slice(),
            ObjectVariant::name_from_bytes(base_font.as_bytes()),
        ),
    ]);
    if !matches!(font, Standard14Font::Symbol | Standard14Font::ZapfDingbats) {
        dict.insert(
            b"Encoding",
            ObjectVariant::name_from_bytes(b"WinAnsiEncoding"),
        );
    }
    dict
}

fn build_page_resources(
    content: &ContentBuilder,
    font_ids: &[ObjectId],
    image_ids: &[ObjectId],
) -> Result<Dictionary, WriteError> {
    let mut resources = Dictionary::default();

    if !content.used_fonts().is_empty() {
        let mut fonts = Dictionary::default();
        for &font_id in content.used_fonts() {
            let &object_id = font_ids.get(font_id.0).ok_or(WriteError::UnknownResource {
                kind: "font",
                index: font_id.0,
            })?;
            fonts.insert(font_id.resource_name(), ObjectVariant::Reference(object_id));
        }
        resources.insert(b"Font", ObjectVariant::Dictionary(fonts));
    }

    if !content.used_images().is_empty() {
        let mut xobjects = Dictionary::default();
        for &image_id in content.used_images() {
            let &object_id = image_ids
                .get(image_id.0)
                .ok_or(WriteError::UnknownResource {
                    kind: "image",
                    index: image_id.0,
                })?;
            xobjects.insert(
                image_id.resource_name(),
                ObjectVariant::Reference(object_id),
            );
        }
        resources.insert(b"XObject", ObjectVariant::Dictionary(xobjects));
    }

    Ok(resources)
}

fn rect_array(coords: [f32; 4]) -> ObjectVariant {
    ObjectVariant::Array(PdfArray::new(
        coords
            .into_iter()
            .map(|value| ObjectVariant::Real(f64::from(value)))
            .collect::<Vec<_>>(),
    ))
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    use pdf_document::reader::PdfReader;
    use pdf_object_reader::text_string;

    #[test]
    fn round_trips_multipage_document_with_metadata_fonts_paths_and_images() {
        let mut builder = DocumentBuilder::new();
        builder
            .set_version(Version::new(1, 7))
            .set_info(DocumentInfo {
                title: Some("Safe-PDF Report — 日本語".to_owned()),
                author: Some("Safe-PDF".to_owned()),
                subject: Some("Builder Round-Trip".to_owned()),
                keywords: Some("pdf, rust".to_owned()),
                creator: Some("safe-pdf-tests".to_owned()),
                producer: Some("pdf-writer".to_owned()),
                creation_date: Some("D:20261222104400Z".to_owned()),
                mod_date: Some("D:20261222104500Z".to_owned()),
            });

        let helvetica = builder.add_standard_font(Standard14Font::Helvetica);
        let helvetica_dup = builder.add_standard_font(Standard14Font::Helvetica);
        assert_eq!(helvetica, helvetica_dup);
        let symbol = builder.add_standard_font(Standard14Font::Symbol);

        let rgb_img = builder
            .add_image_rgb(2, 2, &[255, 0, 0, 0, 255, 0, 0, 0, 255, 255, 255, 0])
            .unwrap();
        let rgba_img = builder
            .add_image_rgba(1, 2, &[10, 20, 30, 128, 40, 50, 60, 255])
            .unwrap();
        let gray_img = builder.add_image_gray(2, 1, &[0, 255]).unwrap();
        let jpeg_img = builder
            .add_image_jpeg(
                4,
                4,
                JpegColorSpace::DeviceRgb,
                vec![0xFF, 0xD8, 0xFF, 0xD9],
            )
            .unwrap();

        // Page 1: A4 portrait with text, vector path, RGB and RGBA images.
        builder.add_page(PageSize::A4, |page| {
            page.set_fill_rgb(0.1, 0.2, 0.3)
                .rectangle(50.0, 50.0, 200.0, 100.0)
                .fill()
                .set_stroke_gray(0.0)
                .set_line_width(2.0)
                .move_to(50.0, 200.0)
                .line_to(250.0, 200.0)
                .stroke()
                .begin_text()
                .set_font(helvetica, 18.0)
                .move_text(72.0, 750.0)
                .show_text("Hello, Safe-PDF!")
                .end_text()
                .draw_image(rgb_img, 72.0, 400.0, 100.0, 100.0)
                .draw_image(rgba_img, 200.0, 400.0, 50.0, 100.0);
        });

        // Page 2: Letter landscape with crop box, rotation, Symbol font, Gray + JPEG images.
        builder.add_page(PageSize::LETTER.landscape(), |page| {
            page.set_crop_box(10.0, 10.0, 782.0, 602.0)
                .set_rotation(90)
                .begin_text()
                .set_font(symbol, 12.0)
                .move_text(36.0, 500.0)
                .show_text_raw(vec![0x61, 0x62])
                .end_text()
                .draw_image(gray_img, 100.0, 100.0, 80.0, 40.0)
                .draw_image(jpeg_img, 200.0, 100.0, 64.0, 64.0);
        });

        let pdf_bytes = builder.finish().unwrap();
        let doc = PdfReader.read_from_bytes(pdf_bytes, None).unwrap();

        assert_eq!(doc.version(), Version::new(1, 7));
        assert_eq!(doc.page_count(), 2);

        // Verify /Info metadata round-tripped via text_string::decode.
        let info = doc.info().expect("Info dictionary should exist");
        let decode_field = |key: &[u8]| -> String {
            let Some(ObjectVariant::String(s)) = info.get(key) else {
                unreachable!("expected string value in /Info dictionary");
            };
            text_string::decode(s.as_bytes()).unwrap()
        };
        assert_eq!(decode_field(b"Title"), "Safe-PDF Report — 日本語");
        assert_eq!(decode_field(b"Author"), "Safe-PDF");
        assert_eq!(decode_field(b"Subject"), "Builder Round-Trip");
        assert_eq!(decode_field(b"Keywords"), "pdf, rust");
        assert_eq!(decode_field(b"Creator"), "safe-pdf-tests");
        assert_eq!(decode_field(b"Producer"), "pdf-writer");
        assert_eq!(decode_field(b"CreationDate"), "D:20261222104400Z");
        assert_eq!(decode_field(b"ModDate"), "D:20261222104500Z");

        // Verify Page 1 geometry, content stream, and minimal /Resources.
        let page1 = doc.get_page(0).unwrap();
        let size1 = page1.page_size().unwrap();
        assert!((size1.width - PageSize::A4.width).abs() < 0.01);
        assert!((size1.height - PageSize::A4.height).abs() < 0.01);
        let ops1 = doc.content_stream(page1).unwrap().unwrap().operators;
        assert!(
            ops1.iter()
                .any(|op| matches!(op, PdfOperatorVariant::ShowText { .. }))
        );
        let res1 = page1.resources.as_ref().expect("page 1 resources");
        assert!(res1.fonts.contains_key(b"F1".as_slice()));
        assert!(!res1.fonts.contains_key(b"F2".as_slice()));
        assert!(res1.xobjects.contains_key(b"Im1".as_slice()));
        assert!(res1.xobjects.contains_key(b"Im2".as_slice()));
        assert!(!res1.xobjects.contains_key(b"Im3".as_slice()));

        // Verify Page 2 crop box, rotation, and minimal /Resources.
        let page2 = doc.get_page(1).unwrap();
        assert_eq!(page2.rotation, Some(90));
        assert!(page2.crop_box.is_some());
        let res2 = page2.resources.as_ref().expect("page 2 resources");
        assert!(!res2.fonts.contains_key(b"F1".as_slice()));
        assert!(res2.fonts.contains_key(b"F2".as_slice()));
        assert!(res2.xobjects.contains_key(b"Im3".as_slice()));
        assert!(res2.xobjects.contains_key(b"Im4".as_slice()));
        assert!(!res2.xobjects.contains_key(b"Im1".as_slice()));
    }

    #[test]
    fn symbol_and_zapf_dingbats_omit_win_ansi_encoding() {
        let helv = standard_font_dictionary(Standard14Font::Helvetica);
        assert_eq!(
            helv.get(b"Encoding"),
            Some(&ObjectVariant::name_from_bytes(b"WinAnsiEncoding"))
        );
        assert_eq!(
            helv.get(b"BaseFont"),
            Some(&ObjectVariant::name_from_bytes(b"Helvetica"))
        );

        for symbolic in [Standard14Font::Symbol, Standard14Font::ZapfDingbats] {
            let dict = standard_font_dictionary(symbolic);
            assert!(dict.get(b"Encoding").is_none());
        }
    }

    #[test]
    fn rejects_unknown_font_or_image_handle() {
        let mut builder = DocumentBuilder::new();
        builder.add_page(PageSize::LETTER, |page| {
            page.begin_text().set_font(FontId(99), 12.0).end_text();
        });
        let err = builder.finish().unwrap_err();
        assert!(matches!(
            err,
            WriteError::UnknownResource {
                kind: "font",
                index: 99
            }
        ));
    }
}
