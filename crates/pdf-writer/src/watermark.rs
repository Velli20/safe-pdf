//! Watermarks.

use pdf_font_embedding::EmbeddedFont;
use pdf_graphics::{
    AlphaConstant, DisplayedBox, Size, TextAlignment, rect::Rect, transform::Transform,
};
use pdf_image::ImageXObject;
use pdf_object_writer::ObjectRef;
use pdf_resources::form::{FormXObject, TransparencyGroup};

use crate::{
    color::ColorSpec,
    content_canvas::ContentCanvas,
    document_assets::DocumentAssets,
    error::{WriteError, WriteResult},
    graphics_state::GraphicsState,
    layout_style::ParagraphStyle,
    new_text::NewText,
    stamp::{Stamp, StampKind},
};

/// The font size that the text of watermarks is laid out at, before it is scaled to the page.
const LAYOUT_FONT_SIZE: f32 = 100.0;

/// Text or an image drawn in the center of pages.
#[derive(Debug, Clone, PartialEq)]
pub struct Watermark {
    /// The name to find it by.
    pub name: String,
    /// What it shows.
    pub content: WatermarkContent,
    /// Its opacity.
    pub opacity: AlphaConstant,
    /// The clockwise angle it is turned by, in degrees, as the page is displayed.
    pub angle: f32,
    /// How much of the width or height of the displayed page it covers once it is turned,
    /// whichever it reaches first. At 1 it touches the edges.
    pub scale: f32,
    /// Whether it is drawn before everything else on the page. Pages that fill their background,
    /// such as scans, hide it then.
    pub is_behind: bool,
}

/// What a watermark shows.
#[derive(Debug, Clone, PartialEq)]
pub enum WatermarkContent {
    /// Text, which is centered. Lines are only broken at line breaks.
    Text {
        /// The text.
        text: String,
        /// The fonts to draw it with. Each character uses the first one that has it.
        fonts: Vec<ObjectRef<EmbeddedFont>>,
        /// The color.
        color: ColorSpec,
    },
    /// An image.
    Image(ObjectRef<ImageXObject>),
}

/// A watermark in a form that pages can share.
pub(crate) struct DrawnWatermark {
    /// The form, with the bottom left corner of the content at the origin.
    form: ObjectRef<FormXObject>,
    /// The size of the content.
    size: Size,
    /// The state that makes it transparent, unless it is opaque.
    transparency: Option<ObjectRef<GraphicsState>>,
}

impl Watermark {
    /// Draws the content into a form of the document of `assets`.
    ///
    /// # Errors
    /// Fails when it has no extent, no font has some of the characters, or a font or the image is
    /// not one of the document.
    pub(crate) fn draw(&self, assets: &mut DocumentAssets) -> WriteResult<DrawnWatermark> {
        // Overlapping glyphs look like one shape when the watermark is transparent.
        let group = Some(TransparencyGroup {
            isolated: true,
            knockout: false,
        });
        let (form, size) = match &self.content {
            WatermarkContent::Text { text, fonts, color } => {
                if text.trim().is_empty() {
                    return Err(WriteError::InvalidPlacement);
                }
                let text = NewText {
                    text: text.clone(),
                    fonts: fonts.clone(),
                    size: LAYOUT_FONT_SIZE,
                    color: color.clone(),
                    style: ParagraphStyle {
                        alignment: TextAlignment::Center,
                        ..ParagraphStyle::default()
                    },
                };
                let size = text.unbroken_size(&assets.fonts)?;
                // Glyphs can reach out of their lines.
                let bounds = Rect::new(size.width, size.height).inset(-LAYOUT_FONT_SIZE);
                let form = assets.draw_form(bounds, group, |canvas| text.draw(size, canvas))?;
                (form, size)
            }
            WatermarkContent::Image(image) => {
                let size = assets.image_size(*image);
                let size = size.ok_or(WriteError::InvalidPlacement)?;
                let bounds = Rect::new(size.width, size.height);
                let form = assets.draw_form(bounds, group, |canvas| {
                    canvas.draw_image(*image, &bounds);
                    Ok(())
                })?;
                (form, size)
            }
        };
        let transparency = if self.opacity == AlphaConstant::OPAQUE {
            None
        } else {
            Some(assets.objects.add(&GraphicsState {
                fill_alpha: self.opacity,
                stroke_alpha: self.opacity,
                ..GraphicsState::default()
            })?)
        };
        Ok(DrawnWatermark {
            form,
            size,
            transparency,
        })
    }

    /// Maps content of `size`, with its bottom left corner at the origin, to the center of
    /// `page`. `None` when nothing could be seen of it.
    fn placement(&self, size: Size, page: &DisplayedBox) -> Option<Transform> {
        let (sine, cosine) = self.angle.to_radians().sin_cos();
        let turned = Size::new(
            (size.width * cosine).abs() + (size.height * sine).abs(),
            (size.width * sine).abs() + (size.height * cosine).abs(),
        );
        let page_size = page.size();
        let fitting = (page_size.width / turned.width).min(page_size.height / turned.height);
        let scale = fitting * self.scale;
        if !scale.is_finite() || scale <= 0.0 {
            return None;
        }
        let mut placed = Transform::from_translate(-size.width / 2.0, -size.height / 2.0);
        // Page coordinates grow upwards, which makes positive angles counterclockwise.
        placed
            .scale(scale, scale)
            .rotate(-self.angle.to_radians())
            .translate(page_size.width / 2.0, page_size.height / 2.0);
        Some(page.matrix().post_concatenated(&placed))
    }
}

impl DrawnWatermark {
    /// Draws it, which is `watermark`, in the center of `page`.
    ///
    /// # Errors
    /// Fails when nothing could be seen of it.
    pub(crate) fn place(
        &self,
        watermark: &Watermark,
        page: &DisplayedBox,
        canvas: &mut ContentCanvas<'_>,
    ) -> WriteResult<()> {
        let matrix = watermark
            .placement(self.size, page)
            .ok_or(WriteError::InvalidPlacement)?;
        let stamp = Stamp {
            kind: StampKind::Watermark,
            name: Some(watermark.name.clone()),
        };
        canvas.stamped(&stamp, |canvas| {
            if let Some(transparency) = self.transparency {
                canvas.set_graphics_state(transparency);
            }
            canvas.draw_form(self.form, &matrix);
            Ok(())
        })
    }
}
