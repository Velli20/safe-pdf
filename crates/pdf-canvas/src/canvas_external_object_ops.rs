//! External object (XObject) rendering operations for PDF canvas.
//!
//! This module handles the rendering of XObjects, which include:
//! - **Image XObjects**: Raster images embedded in PDF documents
//! - **Form XObjects**: Reusable content streams (like vector graphics groups)
//!
//! Images are placed by handing the backend the full image-space to device-space
//! matrix, so rotation, shear and mirroring in the CTM are all preserved.

use std::sync::Arc;

use pdf_graphics::{
    AlphaConstant, BlendMode, Image, MaskMode, PathFillType, PixelFormat, pdf_path::PdfPath,
    rect::Rect, transform::Transform,
};
use pdf_image::{
    InlineImage,
    raster::{stencil_image, transfer_colors},
};
use pdf_resources::{
    form::{FormXObject, TransparencyGroup},
    image_xobject::ImageXObject,
    resource::Resource,
};

use crate::{
    CanvasPath, canvas_backend::CanvasBackend, current_color::PaintTarget, error::PdfCanvasError,
    mask_layer::MaskLayer, pdf_canvas::PdfCanvas, prepared_paint::PaintSource,
    recording_canvas::RecordingCanvas,
};

/// Maps image space onto the PDF unit square.
///
/// Image samples start at the top-left with rows growing downward, while the unit
/// square that the CTM places on the page has its origin at the bottom-left. The
/// matrix `[ 1 0 0 -1 0 1 ]` maps `(u, v)` to `(u, 1 - v)`, so the first sample row
/// lands on the top edge of the placed image.
const IMAGE_SPACE_Y_FLIP: Transform = Transform::from_row(1.0, 0.0, 0.0, -1.0, 0.0, 1.0);

impl<B: CanvasBackend> PdfCanvas<'_, B> {
    /// Invokes (renders) an XObject by name from the current resource dictionary.
    ///
    /// This method handles two types of XObjects:
    ///
    /// ## Image XObjects
    ///
    /// Raster images are rendered by:
    /// 1. Extracting image metadata (dimensions, color space, encoding)
    /// 2. Composing the CTM with the image-space to unit-square mapping
    /// 3. Expanding indexed colors to RGB if necessary
    /// 4. Delegating actual drawing to the canvas backend
    ///
    /// ## Form XObjects
    ///
    /// Form XObjects are self-contained content streams that can include
    /// their own resources. They are rendered by recursively processing
    /// the form's content stream with the form's transformation matrix.
    ///
    /// A name that resolves to no XObject paints nothing.
    pub(crate) fn invoke_xobject(&mut self, xobject_name: &[u8]) -> Result<(), PdfCanvasError> {
        // A name the current resources lack, such as one drawn by a pattern cell whose
        // own resources omit /XObject, resolves through the page's resources.
        let Some(xobject) = self
            .state
            .resources
            .xobject(xobject_name)
            .or_else(|| self.page.resources.as_ref()?.xobject(xobject_name))
        else {
            // An unresolvable XObject is skipped so the rest of the content still renders.
            return Ok(());
        };

        match xobject.as_ref() {
            Resource::Image(image) => self.render_image_xobject(image)?,
            Resource::Form(form) => {
                let form = form.get()?;
                match form.group {
                    Some(TransparencyGroup { isolated }) => {
                        self.render_transparency_group(&form, isolated)?;
                    }
                    None => self.render_form(&form, form.matrix)?,
                }
            }
            // An unavailable image, or a resource that is not an XObject, paints nothing.
            _ => {}
        }

        Ok(())
    }

    /// Paints a transparency group as one object under the soft mask, nonstroking alpha
    /// constant and blend mode active at `Do`.
    ///
    /// These apply to the group's result. The group's contents start with alpha 1, the
    /// Normal blend mode and no soft mask, so a `gs` inside the group cannot override the
    /// outer values, and an `/SMask /None` inside it leaves the outer mask in effect. The
    /// contents are recorded first because a layer's callback holds only the backend.
    ///
    /// An `isolated` group's contents composite against a transparent backdrop rather than
    /// the page, so they always get their own layer: a blend mode inside the group must not
    /// meet what lies beneath it.
    fn render_transparency_group(
        &mut self,
        form: &FormXObject,
        isolated: bool,
    ) -> Result<(), PdfCanvasError> {
        let state = &self.state;
        let alpha = state.paint.fill_alpha();
        let blend_mode = state
            .paint
            .blend_mode
            .filter(|mode| *mode != BlendMode::Normal);
        let mask = state.soft_mask.clone();
        // A non-isolated group's contents painted straight onto the backdrop composite
        // the same way.
        if !isolated && mask.is_none() && alpha == AlphaConstant::OPAQUE && blend_mode.is_none() {
            return self.render_form(form, form.matrix);
        }
        // A nested canvas restarts its optional content, so hidden content stops here.
        if self.content_hidden() {
            return Ok(());
        }
        let mut initial_state = self.state.clone();
        initial_state.soft_mask = None;
        initial_state.paint.set_fill_alpha(AlphaConstant::OPAQUE);
        initial_state.paint.set_stroke_alpha(AlphaConstant::OPAQUE);
        initial_state.paint.blend_mode = None;
        let size = self.device_rect().size();
        let text_glyphs = self.text_glyphs.take();
        let group = self.record_nested(size, initial_state, text_glyphs, |canvas| {
            canvas.render_form(form, form.matrix)
        })?;
        // The layer encloses the mask so that its blend mode meets the real backdrop.
        self.canvas
            .with_group_layer(alpha.value(), blend_mode, |backend| match &mask {
                Some(mask) => backend.with_mask_layer(mask, |backend| group.replay(backend)),
                None => group.replay(backend),
            })
    }

    /// Decodes inline image samples before applying the current painting state; an inline
    /// image whose data cannot be decoded paints nothing, like an image XObject, as does
    /// one that names a color space missing from the current resources.
    pub(crate) fn paint_inline_image(&mut self, image: &InlineImage) -> Result<(), PdfCanvasError> {
        let resources = &self.state.resources;
        let image = match image.resolve(|name| resources.color_space(name)) {
            Ok(Some(image)) => image,
            // Entries that do not fit the named color space leave nothing to draw, as they
            // do for an image whose header defines its color space.
            Ok(None) | Err(_) => return Ok(()),
        };
        let decoded = match image.decode(None) {
            Ok(decoded) => decoded,
            Err(error) if error.is_unreadable_data() => return Ok(()),
            Err(error) => return Err(PdfCanvasError::InvalidImageData(error.to_string())),
        };

        self.render_decoded_image(&decoded, true)
    }
}

impl<B: CanvasBackend> PdfCanvas<'_, B> {
    /// Renders an image XObject to the canvas; an image whose data cannot be decoded
    /// paints nothing.
    ///
    /// An image's own `/SMask` overrides the soft mask in the graphics state, so such an
    /// image is painted with only its own mask.
    fn render_image_xobject(&mut self, xobject: &Arc<ImageXObject>) -> Result<(), PdfCanvasError> {
        let Some(image) = self.image_cache.get_or_decode(xobject)? else {
            return Ok(());
        };
        if xobject.has_soft_mask() {
            return self.without_soft_mask(|canvas| canvas.render_decoded_image(&image, false));
        }
        self.render_decoded_image(&image, false)
    }

    /// Runs `paint` with the graphics state's soft mask set aside, then restores it.
    fn without_soft_mask(
        &mut self,
        paint: impl FnOnce(&mut Self) -> Result<(), PdfCanvasError>,
    ) -> Result<(), PdfCanvasError> {
        let mask = self.state.soft_mask.take();
        let result = paint(self);
        self.state.soft_mask = mask;
        result
    }

    /// Paints a decoded image through the current transfer function.
    ///
    /// An image mask's coverage is painted in the current non-stroking color, which may
    /// be a pattern.
    fn render_decoded_image(
        &mut self,
        image: &Image,
        inline_image: bool,
    ) -> Result<(), PdfCanvasError> {
        if image.pixel_format == PixelFormat::Alpha8 {
            // Hidden optional content paints nothing, so skip preparing its paint.
            if self.content_hidden() {
                return Ok(());
            }
            // A fill pattern that leaves no marks paints nothing.
            let Some(fill) = self.prepare_source(PaintTarget::Fill)? else {
                return Ok(());
            };
            if fill.pattern.is_some() {
                return self.paint_image_mask_with_pattern(image, &fill);
            }
            let [r, g, b, _] = self.state.paint.fill_color.to_rgba8();
            let stencil = stencil_image(image, [r, g, b])?;
            return self.render_decoded_image(&stencil, inline_image);
        }
        if let Some(tables) = self.state.transfer.as_deref() {
            let transferred = transfer_colors(image, tables)?;
            return self.draw_decoded_image(&transferred, inline_image);
        }
        self.draw_decoded_image(image, inline_image)
    }

    /// Draws a color image under the current transform, blend mode, alpha and soft mask.
    fn draw_decoded_image(
        &mut self,
        image: &Image,
        inline_image: bool,
    ) -> Result<(), PdfCanvasError> {
        let transform = self.image_transform()?;
        let paint = &self.state.paint;
        let blend_mode = paint.blend_mode;
        // Images paint with the non-stroking alpha constant (`ca`).
        let alpha = paint.fill_alpha().value();
        self.with_soft_mask(|backend| {
            if inline_image {
                backend.draw_inline_image(image, blend_mode, alpha, transform)
            } else {
                backend.draw_image(image, blend_mode, alpha, transform)
            }
        })
    }

    /// Returns the matrix that places the current image's samples in device space.
    fn image_transform(&self) -> Result<Transform, PdfCanvasError> {
        Ok(self.state.transform.post_concatenated(&IMAGE_SPACE_Y_FLIP))
    }

    /// Paints the pattern `fill` where the image mask's coverage paints.
    ///
    /// The device pixels the image can touch are filled with the pattern inside a mask
    /// layer whose alpha is the stencil, so the stencil alone shapes the result.
    fn paint_image_mask_with_pattern(
        &mut self,
        image: &Image,
        fill: &PaintSource,
    ) -> Result<(), PdfCanvasError> {
        let transform = &self.state.transform;
        transform.validate()?;
        let cover = transform.map_rect(&Rect::UNIT_RECT).pixel_cover();
        // An image outside the canvas paints nothing.
        let Some(bounds) = cover.intersection(&self.device_rect()) else {
            return Ok(());
        };
        let stencil = self.image_mask_layer(image, &bounds)?;
        let area = PdfPath::from(&bounds);
        let area = CanvasPath::device(&area);
        let blend_mode = self
            .state
            .paint
            .blend_mode
            .filter(|mode| *mode != BlendMode::Normal);
        let soft_mask = self.state.soft_mask.as_ref();
        let paint = |backend: &mut B| {
            backend.with_mask_layer(&stencil, |backend| {
                fill.fill(backend, &area, PathFillType::Winding, None)
            })
        };
        let paint_masked = |backend: &mut B| match soft_mask {
            Some(mask) => backend.with_mask_layer(mask, paint),
            None => paint(backend),
        };
        // The group encloses the masks so that its blend mode meets the real backdrop.
        match blend_mode {
            Some(_) => self.canvas.with_group_layer(
                AlphaConstant::OPAQUE.value(),
                blend_mode,
                paint_masked,
            ),
            None => paint_masked(self.canvas),
        }
    }

    /// Records the image mask at its device placement as an alpha mask layer covering the
    /// device-space `bounds`.
    fn image_mask_layer(&self, image: &Image, bounds: &Rect) -> Result<MaskLayer, PdfCanvasError> {
        let transform = Transform::from_translate(-bounds.left, -bounds.top)
            .post_concatenated(&self.image_transform()?);
        let mut recording = RecordingCanvas::new(bounds.width(), bounds.height());
        // The recording becomes an alpha mask, so the stencil's samples are its only opacity.
        recording.draw_image(image, None, AlphaConstant::OPAQUE.value(), transform)?;
        Ok(MaskLayer::new(
            Arc::new(recording),
            Transform::from_translate(bounds.left, bounds.top),
            MaskMode::Alpha,
            None,
        )?)
    }
}
