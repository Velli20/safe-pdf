use std::sync::Arc;

use pdf_graphics::{color::Color, transform::Transform};
use pdf_resources::pattern::Pattern;

use crate::prepared_paint::PatternShader;

/// The last pattern shader prepared, reused while the same pattern paints at the same
/// transform and cell color, such as across the glyphs of one text run.
#[derive(Default)]
pub(crate) struct PatternShaderCache {
    /// The cached shader and what it was prepared for, or `None` before the first one.
    entry: Option<PatternShaderEntry>,
}

/// A prepared pattern shader and the inputs it was prepared from.
struct PatternShaderEntry {
    /// The pattern the shader paints.
    ///
    /// Holding the pattern keeps its address unique, so pointer equality identifies it.
    pattern: Arc<Pattern>,
    /// The pattern-space to device-space transform the shader was prepared under.
    transform: Transform,
    /// The color an uncolored tiling cell was painted in; `None` for every other pattern.
    cell_color: Option<Color>,
    /// The prepared shader.
    shader: PatternShader,
}

impl PatternShaderCache {
    /// Returns the cached shader when it was prepared for `pattern` under `transform`
    /// with `cell_color`.
    pub(crate) fn get(
        &self,
        pattern: &Arc<Pattern>,
        transform: &Transform,
        cell_color: Option<Color>,
    ) -> Option<&PatternShader> {
        self.entry
            .as_ref()
            .filter(|entry| {
                Arc::ptr_eq(&entry.pattern, pattern)
                    && entry.transform == *transform
                    && entry.cell_color == cell_color
            })
            .map(|entry| &entry.shader)
    }

    /// Replaces the cached shader with `shader`, prepared for `pattern` under `transform`
    /// with `cell_color`.
    pub(crate) fn insert(
        &mut self,
        pattern: Arc<Pattern>,
        transform: Transform,
        cell_color: Option<Color>,
        shader: PatternShader,
    ) {
        self.entry = Some(PatternShaderEntry {
            pattern,
            transform,
            cell_color,
            shader,
        });
    }
}
