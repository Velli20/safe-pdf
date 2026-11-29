//! The shading operator (`sh`).
use crate::CanvasPath;

use pdf_graphics::{PathFillType, pdf_path::PdfPath};

use crate::{
    canvas_backend::CanvasBackend,
    error::PdfCanvasError,
    pdf_canvas::PdfCanvas,
    prepared_paint::{PaintSource, PatternShader},
};

impl<B: CanvasBackend> PdfCanvas<'_, B> {
    /// Prepares a shading paint and fills the current clip through the selected soft mask.
    ///
    /// A shading name missing from the resources paints nothing.
    pub(crate) fn paint_shading(&mut self, shading_name: &[u8]) -> Result<(), PdfCanvasError> {
        let state = &self.state;

        let Some(shading) = state
            .resources
            .as_ref()
            .and_then(|r| r.shading(shading_name))
        else {
            // An unresolvable shading is skipped so the rest of the content still renders.
            return Ok(());
        };

        // Paints the area of the current clipping path with the shading pattern named
        let page;
        let path = match &state.clip_path {
            Some(clip) => clip.clone(),
            // If no clip path exists, the entire page is used.
            None => {
                page = PdfPath::from(&self.device_rect());
                CanvasPath::device(&page)
            }
        };

        let blend_mode = state.paint.blend_mode;
        let source = PaintSource {
            color: state.paint.fill_color,
            pattern: Some(PatternShader::shading(&shading, &state.transform, false)?),
        };

        self.with_soft_mask(|backend| {
            source.fill(backend, &path, PathFillType::Winding, blend_mode)
        })
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use pdf_document::page::PdfPage;
    use pdf_resources::resources::Resources;
    use pdf_text_engine::bundled_font_system;

    use crate::{pdf_canvas::PdfCanvas, recording_canvas::RecordingCanvas};

    #[test]
    /// Verifies that `sh` with a shading name missing from the resources paints nothing.
    fn missing_shading_is_skipped() {
        let page = PdfPage {
            contents: None,
            annotations: None,
            media_box: None,
            crop_box: None,
            resources: Some(Arc::new(Resources::default())),
            rotation: None,
            annotation_id_high_watermark: 0,
        };
        let mut backend = RecordingCanvas::new(100.0, 100.0);
        let mut canvas = PdfCanvas::new(&mut backend, &page, None, bundled_font_system())
            .expect("canvas should build");

        canvas
            .paint_shading(b"sh6")
            .expect("missing shading should be skipped");
    }
}
