//! PDF graphics-state selection and save/restore operators.
use std::sync::Arc;

use pdf_graphics::DashPattern;
use pdf_resources::{external_graphics_state::ExternalGraphicsStateKey, resource::Resource};

use crate::{canvas_backend::CanvasBackend, error::PdfCanvasError, pdf_canvas::PdfCanvas};

impl<B: CanvasBackend> PdfCanvas<'_, B> {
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
                    self.state.paint.set_stroke_alpha(*alpha);
                }
                ExternalGraphicsStateKey::NonStrokingAlpha(alpha) => {
                    self.state.paint.set_fill_alpha(*alpha);
                }
                ExternalGraphicsStateKey::Transfer(transfer) => {
                    self.state.transfer = transfer.clone();
                }
            }
        }
        Ok(())
    }
}
