//! PDF graphics-state selection and save/restore operators.
use std::sync::Arc;

use pdf_graphics::{DashPattern, LineCap, LineJoin, transform::Transform};
use pdf_resources::{external_graphics_state::ExternalGraphicsStateKey, resource::Resource};

use crate::{canvas_backend::CanvasBackend, error::PdfCanvasError, pdf_canvas::PdfCanvas};

impl<B: CanvasBackend> PdfCanvas<'_, B> {
    /// Concatenates the supplied matrix with the current PDF transformation.
    pub(crate) fn concat_matrix(&mut self, transform: &Transform) -> Result<(), PdfCanvasError> {
        // PDF 'cm' operator: update the current transformation matrix (CTM) by
        // concatenating the provided matrix [a b c d e f] onto the current CTM.
        //
        // With our `Transform` convention, `post_concat` performs a post-multiply:
        //   CTM_new = CTM_old × M_incoming
        self.state.transform.post_concat(transform);
        Ok(())
    }

    /// Updates the width used for subsequent path strokes.
    pub(crate) fn set_line_width(&mut self, width: f32) -> Result<(), PdfCanvasError> {
        self.state.paint.line_width = width;
        Ok(())
    }

    /// Updates the end-cap style used for subsequent path strokes.
    pub(crate) fn set_line_cap(&mut self, cap_style: LineCap) -> Result<(), PdfCanvasError> {
        self.state.paint.line_cap = cap_style;
        Ok(())
    }

    /// Updates the corner-join style used for subsequent path strokes.
    pub(crate) fn set_line_join(&mut self, line_join: LineJoin) -> Result<(), PdfCanvasError> {
        self.state.paint.line_join = line_join;
        Ok(())
    }

    /// Updates the maximum miter length relative to stroke width.
    pub(crate) fn set_miter_limit(&mut self, miter_limit: f32) -> Result<(), PdfCanvasError> {
        self.state.paint.miter_limit = miter_limit;
        Ok(())
    }

    /// Validates and stores dash intervals and their starting phase.
    pub(crate) fn set_dash_pattern(
        &mut self,
        dash_array: &[f32],
        dash_phase: f32,
    ) -> Result<(), PdfCanvasError> {
        self.state.paint.dash_pattern =
            DashPattern::new(dash_array.to_vec(), dash_phase)?.map(Arc::new);
        Ok(())
    }

    /// Applies extended graphics-state entries, preparing soft-mask recordings when selected.
    pub(crate) fn set_graphics_state_from_dict(
        &mut self,
        dict_name: &[u8],
    ) -> Result<(), PdfCanvasError> {
        let resources = self
            .state
            .resources
            .clone()
            .ok_or(PdfCanvasError::PageResourcesMissing)?;

        let Some(states) = resources.external_graphics_state(dict_name) else {
            // If the specified `ExtGState` is not found, the ignored parameters should not cause an error.
            return Ok(());
        };

        for state in &states.params {
            match state {
                ExternalGraphicsStateKey::LineWidth(width) => self.state.paint.line_width = *width,
                ExternalGraphicsStateKey::LineCap(cap) => {
                    self.state.paint.line_cap = *cap;
                }
                ExternalGraphicsStateKey::LineJoin(join) => {
                    self.state.paint.line_join = *join;
                }
                ExternalGraphicsStateKey::MiterLimit(miter) => {
                    self.state.paint.miter_limit = *miter;
                }
                ExternalGraphicsStateKey::DashPattern(dash_pattern) => {
                    self.state.paint.dash_pattern = Some(Arc::clone(dash_pattern));
                }
                ExternalGraphicsStateKey::Font(font, font_size) => {
                    let resource = font.get()?;
                    if let Resource::Font { font, resources } = resource.as_ref() {
                        let handle = self.load_pdf_font(font)?;
                        self.state.text_state.font = Some(handle);
                        if let Some(resources) = resources {
                            self.state.text_state.resources = Some(resources.get()?);
                        }
                    } else {
                        return Err(PdfCanvasError::UnsupportedFeature(
                            "ExtGState: Font resource is not a font".into(),
                        ));
                    }

                    self.state.text_state.style.font_size = *font_size;
                }
                ExternalGraphicsStateKey::BlendMode(mode) => {
                    self.state.paint.blend_mode = Some(*mode);
                }
                ExternalGraphicsStateKey::SoftMask(smask) => {
                    // Handle the `/SMask` entry from an `ExtGState` dictionary.
                    if let Some(smask) = smask.as_ref() {
                        let smask = smask.get()?;
                        // An unusable mask leaves the current one in effect.
                        if let Some(layer) = self.soft_mask_layer(&smask)? {
                            self.state.soft_mask = Some(layer);
                        }
                    } else {
                        self.state.soft_mask = None;
                    }
                }
                ExternalGraphicsStateKey::StrokingAlpha(alpha) => {
                    self.set_stroking_alpha(*alpha)?;
                }
                ExternalGraphicsStateKey::NonStrokingAlpha(alpha) => {
                    self.set_non_stroking_alpha(*alpha)?;
                }
                ExternalGraphicsStateKey::Transfer(transfer) => {
                    self.state.transfer = transfer.clone();
                }
                ExternalGraphicsStateKey::StrokingOverprint(overprint) => {
                    self.state.overprint.stroke = *overprint;
                }
                ExternalGraphicsStateKey::NonStrokingOverprint(overprint) => {
                    self.state.overprint.fill = *overprint;
                }
                ExternalGraphicsStateKey::OverprintMode(mode) => {
                    self.state.overprint.mode = *mode;
                }
            }
        }
        Ok(())
    }
}
