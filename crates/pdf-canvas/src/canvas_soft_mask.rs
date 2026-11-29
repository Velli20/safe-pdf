//! Soft-mask recording for an `ExtGState` `/SMask`.
use std::sync::Arc;

use pdf_graphics::{
    MaskMode, PathFillType, color::Color, pdf_path::PdfPath, rect::Rect, transform::Transform,
};
use pdf_resources::{form::FormXObject, soft_mask::SoftMask};

use crate::{
    CanvasPath,
    canvas_backend::CanvasBackend,
    canvas_state::CanvasState,
    error::PdfCanvasError,
    mask_layer::MaskLayer,
    pdf_canvas::PdfCanvas,
    recording_canvas::{RecordingCanvas, fits_offscreen_recording},
};

impl<B: CanvasBackend> PdfCanvas<'_, B> {
    /// Records the mask that `smask` selects, mapped from mask space to the device.
    ///
    /// Returns `None` for an unknown mask subtype, or for a group without bounds or with
    /// bounds too large to record offscreen.
    pub(crate) fn soft_mask_layer(
        &mut self,
        smask: &SoftMask,
    ) -> Result<Option<MaskLayer>, PdfCanvasError> {
        if matches!(smask.mask_type, MaskMode::Unknown(_)) {
            return Ok(None);
        }
        let form = smask.shape.get()?;
        let Some(region) = self.soft_mask_region(&form, smask.backdrop) else {
            return Ok(None);
        };
        let recording = self.record_soft_mask_group(&form, &region, smask.backdrop)?;
        let mask_to_user = Transform::from_translate(region.left, region.top);
        Ok(Some(MaskLayer::new(
            Arc::new(recording),
            self.state.transform.post_concatenated(&mask_to_user),
            smask.mask_type.clone(),
            smask.transfer.clone(),
        )?))
    }

    /// Returns the user-space region the mask of `form` is recorded over, or `None` when
    /// the group has no bounds or they are too large to record offscreen.
    ///
    /// Without a `backdrop`, coverage outside the group's bounds is zero, so the region is
    /// those bounds. A luminosity mask's group composites over its `backdrop`, which also
    /// gives the mask its value outside the bounds, so the region is then the visible area.
    fn soft_mask_region(&self, form: &FormXObject, backdrop: Option<Color>) -> Option<Rect> {
        form.bbox
            .as_ref()
            .filter(|bbox| fits_offscreen_recording(bbox))?;
        let bounds = form.bounds().filter(fits_offscreen_recording)?;
        Some(match backdrop {
            Some(_) => self
                .visible_user_rect()
                .filter(fits_offscreen_recording)
                .unwrap_or(bounds),
            None => bounds,
        })
    }

    /// Records `form` over the user-space `region`, composited over `backdrop` if any.
    ///
    /// # Errors
    /// Returns an error if recording the group fails.
    fn record_soft_mask_group(
        &mut self,
        form: &FormXObject,
        region: &Rect,
        backdrop: Option<Color>,
    ) -> Result<RecordingCanvas, PdfCanvasError> {
        // Backends cover only `[0, w] x [0, h]` of mask space, so mask space starts at
        // the region's origin in the current user space.
        let user_to_mask = Transform::from_translate(-region.left, -region.top)
            .post_concatenated(&form.matrix.unwrap_or_else(Transform::identity));
        self.record_nested(region.size(), CanvasState::default(), None, |canvas| {
            if let Some(color) = backdrop {
                canvas.paint_backdrop(color)?;
            }
            canvas.render_form(form, Some(user_to_mask))
        })
    }

    /// Fills the whole surface with an opaque backdrop `color`.
    fn paint_backdrop(&mut self, color: Color) -> Result<(), PdfCanvasError> {
        let surface = PdfPath::from(&self.device_rect());
        self.canvas.fill_path(
            &CanvasPath::device(&surface),
            PathFillType::Winding,
            color.opaque(),
            None,
            None,
        )
    }
}
