use std::sync::Arc;

use pdf_content_stream_operators::variants::PdfOperatorVariant;
use pdf_graphics::{color::Color, transform::Transform};
use pdf_resources::pattern::{Pattern, TilingPattern};
use pdf_shading::model::Shading;

use crate::{
    canvas_backend::{CanvasBackend, Shader},
    current_color::PaintTarget,
    error::PdfCanvasError,
    pdf_canvas::PdfCanvas,
    prepared_paint::{PaintSource, PatternShader},
    recording_canvas::{RecordingCanvas, fits_offscreen_recording},
    tiling_shader::{TilingShader, TilingShaderError, validate_geometry},
};

/// What a pattern shader was prepared for: the pattern and its pattern-space to
/// device-space transform.
pub(crate) struct PatternKey {
    /// The pattern the shader paints.
    ///
    /// Holding the pattern keeps its address unique, so pointer equality identifies it.
    pattern: Arc<Pattern>,
    /// The transform the shader was prepared under.
    transform: Transform,
}

impl PartialEq for PatternKey {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.pattern, &other.pattern) && self.transform == other.transform
    }
}

/// What a tiling shader was recorded for: the pattern, and the color an uncolored cell
/// was painted in.
#[derive(PartialEq)]
pub(crate) struct TilingCellKey {
    /// The pattern and its transform.
    pattern: PatternKey,
    /// The color an uncolored cell was painted in; `None` for a colored pattern.
    cell_color: Option<Color>,
}

impl<B: CanvasBackend> PdfCanvas<'_, B> {
    /// Works out what `target` paints with: the current color, through the active
    /// pattern if any, or `None` when the pattern leaves no marks.
    ///
    /// # Errors
    /// Returns an error if pattern rendering fails.
    pub(crate) fn prepare_source(
        &mut self,
        target: PaintTarget,
    ) -> Result<Option<PaintSource>, PdfCanvasError> {
        let color = self.state.paint_color(target);
        let Some(pattern) = self.state.current_color(target).pattern.clone() else {
            return Ok(Some(PaintSource::solid(color)));
        };
        let transform = self.state.pattern_transform(&pattern);
        match pattern.as_ref() {
            Pattern::Shading { shading, .. } => {
                let shader = self.shading_pattern_shader(&pattern, shading, transform)?;
                Ok(Some(PaintSource::patterned(color, shader)))
            }
            Pattern::Tiling(tiling) => {
                self.tiling_pattern_source(&pattern, tiling, transform, color)
            }
        }
    }

    /// Returns the shader of the shading pattern `pattern`, whose shading is `shading`,
    /// painted under `transform`.
    ///
    /// # Errors
    /// Returns an error if the shading cannot be prepared.
    fn shading_pattern_shader(
        &mut self,
        pattern: &Arc<Pattern>,
        shading: &Shading,
        transform: Transform,
    ) -> Result<PatternShader, PdfCanvasError> {
        let key = PatternKey {
            pattern: Arc::clone(pattern),
            transform,
        };
        if let Some(shader) = self.shading_shaders.get(&key) {
            return Ok(shader.clone());
        }
        // A shading pattern paints its `/Background`, which the `sh` operator ignores.
        let shader = PatternShader::shading(shading, &transform, true)?;
        self.shading_shaders.insert(key, shader.clone());
        Ok(shader)
    }

    /// Works out what the tiling pattern `pattern`, described by `tiling`, paints with
    /// under `transform` when selected together with `color`.
    ///
    /// An empty cell or a zero repeat step tiles nothing, so painting leaves no marks.
    /// A cell too large to record offscreen paints `color` instead.
    ///
    /// # Errors
    /// Returns an error if recording the cell fails.
    fn tiling_pattern_source(
        &mut self,
        pattern: &Arc<Pattern>,
        tiling: &TilingPattern,
        transform: Transform,
        color: Color,
    ) -> Result<Option<PaintSource>, PdfCanvasError> {
        if validate_geometry(&tiling.bbox, tiling.step()).is_err() {
            return Ok(None);
        }
        if !fits_offscreen_recording(&tiling.bbox) {
            return Ok(Some(PaintSource::solid(color)));
        }
        let cell_color = tiling.cell_color(color);
        let shader = self.tiling_pattern_shader(pattern, tiling, transform, cell_color)?;
        Ok(Some(PaintSource::patterned(color, shader)))
    }

    /// Returns the shader repeating the cell of the tiling pattern `pattern` under
    /// `transform`, with the cell painted in `cell_color` when the pattern is uncolored.
    ///
    /// # Errors
    /// Returns an error if recording the cell fails.
    fn tiling_pattern_shader(
        &mut self,
        pattern: &Arc<Pattern>,
        tiling: &TilingPattern,
        transform: Transform,
        cell_color: Option<Color>,
    ) -> Result<PatternShader, PdfCanvasError> {
        let key = TilingCellKey {
            pattern: PatternKey {
                pattern: Arc::clone(pattern),
                transform,
            },
            cell_color,
        };
        if let Some(shader) = self.tiling_shaders.get(&key) {
            return Ok(shader.clone());
        }
        let shader = PatternShader {
            shader: Shader::TilingPatternImage(
                self.record_tiling_shader(tiling, transform, cell_color)?,
            ),
            clip: None,
        };
        self.tiling_shaders.insert(key, shader.clone());
        Ok(shader)
    }

    /// Records a tiling pattern's cell and prepares the shader that repeats it.
    ///
    /// A `cell_color` marks an uncolored pattern: the cell is painted in that color, and
    /// the cell's own color operators are skipped. A cell too costly to replay, such as
    /// one built from deeply nested patterns, paints nothing instead of failing the page.
    ///
    /// # Errors
    /// Returns an error if recording the cell fails or the tiling geometry is invalid.
    fn record_tiling_shader(
        &mut self,
        tiling: &TilingPattern,
        transform: Transform,
        cell_color: Option<Color>,
    ) -> Result<TilingShader, PdfCanvasError> {
        let mut uncolored_filter = PdfOperatorVariant::sets_color;
        let filter: Option<&mut dyn FnMut(&PdfOperatorVariant) -> bool> = match cell_color {
            Some(_) => Some(&mut uncolored_filter),
            None => None,
        };
        let cell = self.record_content_stream(
            &tiling.content_stream,
            None,
            &tiling.bbox,
            Some(tiling.resources.get()?),
            filter,
            cell_color,
        )?;
        let bbox = tiling.bbox;
        let step = tiling.step();
        match TilingShader::new(Arc::new(cell), transform, bbox, step) {
            Err(TilingShaderError::ReplayLimitExceeded) => {
                let blank_cell = RecordingCanvas::new(bbox.width(), bbox.height());
                Ok(TilingShader::new(
                    Arc::new(blank_cell),
                    transform,
                    bbox,
                    step,
                )?)
            }
            shader => Ok(shader?),
        }
    }
}
