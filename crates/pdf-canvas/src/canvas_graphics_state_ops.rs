//! PDF graphics-state selection and save/restore operators.
use std::sync::Arc;

use pdf_graphics::DashPattern;
use pdf_resources::{
    external_graphics_state::{ExternalGraphicsStateFont, SoftMaskSelection},
    resource::Resource,
};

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

        let Some(state) = resources.external_graphics_state(dict_name) else {
            // If the specified `ExtGState` is not found, the ignored parameters should not cause an error.
            return Ok(());
        };

        let paint = &mut self.state.paint;
        if let Some(width) = state.line_width {
            paint.line_width = width;
        }
        if let Some(cap) = state.line_cap {
            paint.line_cap = cap;
        }
        if let Some(join) = state.line_join {
            paint.line_join = join;
        }
        if let Some(miter) = state.miter_limit {
            paint.miter_limit = miter;
        }
        if let Some(dash_pattern) = &state.dash_pattern {
            paint.dash_pattern = Some(Arc::clone(dash_pattern));
        }
        if let Some(mode) = state.blend_mode {
            paint.blend_mode = Some(mode);
        }
        if let Some(alpha) = state.stroking_alpha {
            paint.set_stroke_alpha(alpha);
        }
        if let Some(alpha) = state.non_stroking_alpha {
            paint.set_fill_alpha(alpha);
        }
        if let Some(transfer) = &state.transfer {
            self.state.transfer = transfer.tables.clone();
        }
        if let Some(font) = &state.font {
            self.select_graphics_state_font(font)?;
        }
        if let Some(soft_mask) = &state.soft_mask {
            self.select_graphics_state_soft_mask(soft_mask)?;
        }
        Ok(())
    }

    /// Selects the font and size of an `ExtGState` `/Font` entry.
    fn select_graphics_state_font(
        &mut self,
        font: &ExternalGraphicsStateFont,
    ) -> Result<(), PdfCanvasError> {
        let resource = font.font.get()?;
        let Resource::Font {
            font: pdf_font,
            resources,
        } = resource.as_ref()
        else {
            return Err(PdfCanvasError::UnsupportedFeature(
                "ExtGState: Font resource is not a font".into(),
            ));
        };
        let handle = self.load_pdf_font(pdf_font)?;
        self.state.text_state.font = Some(handle);
        if let Some(resources) = resources {
            self.state.text_state.resources = Some(resources.get()?);
        }
        self.state.text_state.style.font_size = font.size;
        Ok(())
    }

    /// Selects or removes the soft mask of an `ExtGState` `/SMask` entry, preparing its
    /// recording. An unusable mask leaves the current one in effect.
    fn select_graphics_state_soft_mask(
        &mut self,
        soft_mask: &SoftMaskSelection,
    ) -> Result<(), PdfCanvasError> {
        match soft_mask {
            SoftMaskSelection::Mask(mask) => {
                let mask = mask.get()?;
                if let Some(layer) = self.soft_mask_layer(&mask)? {
                    self.state.soft_mask = Some(layer);
                }
            }
            SoftMaskSelection::Remove => self.state.soft_mask = None,
        }
        Ok(())
    }
}
