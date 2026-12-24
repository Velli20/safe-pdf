//! Drawing into a page, form XObject, tiling pattern or annotation appearance.

use pdf_graphics::{
    PathFillType, pdf_path::PdfPath, point::Point, rect::Rect, transform::Transform,
};

use crate::{
    color::ColorSpec, content_builder::ContentBuilder, document_assets::DocumentAssets,
    error::WriteResult, font::ShapedText, form_xobject::FormXObject, graphics_state::GraphicsState,
    image::ImageXObject, layer::Layer, object_ref::ObjectRef, path_paint::PathPaint,
    pattern::Gradient, resource_builder::ResourceBuilder, structure_tree::StructureElementId,
};

/// Draws into one content stream.
///
/// Coordinates are PDF user space: the origin is at the bottom left and `y` points up.
/// Changes that must be undone are made by methods taking a closure, so that saves and
/// restores, and the begin and end of marked content, always pair up.
pub struct ContentCanvas<'a> {
    /// The document drawn into.
    assets: &'a mut DocumentAssets,
    /// The operators drawn so far.
    content: &'a mut ContentBuilder,
    /// The resources named so far.
    resources: &'a mut ResourceBuilder,
}

impl<'a> ContentCanvas<'a> {
    /// Creates a canvas appending to `content` and naming what it uses in `resources`.
    pub fn new(
        assets: &'a mut DocumentAssets,
        content: &'a mut ContentBuilder,
        resources: &'a mut ResourceBuilder,
    ) -> Self {
        Self {
            assets,
            content,
            resources,
        }
    }

    /// The document's fonts, objects and structure, for shaping text or adding resources
    /// while drawing.
    pub fn assets(&mut self) -> &mut DocumentAssets {
        self.assets
    }

    /// Runs `draw`, then restores the graphics state, including the transform and clip.
    ///
    /// # Errors
    /// Propagates the failure of `draw`.
    pub fn scoped(
        &mut self,
        draw: impl FnOnce(&mut ContentCanvas<'_>) -> WriteResult<()>,
    ) -> WriteResult<()> {
        todo!("wrap draw in q and Q")
    }

    /// Maps what is drawn next through `matrix`, before the transforms already in effect.
    pub fn transform(&mut self, matrix: &Transform) {
        todo!("emit cm")
    }

    /// Restricts what is drawn next to the inside of `path`.
    pub fn clip(&mut self, path: &PdfPath, rule: PathFillType) {
        todo!("emit the path, W or W*, and n")
    }

    /// Applies opacity, blending and masking to what is drawn next.
    pub fn set_graphics_state(&mut self, state: ObjectRef<GraphicsState>) {
        todo!("name the state and emit gs")
    }

    /// Fills and strokes `path`.
    ///
    /// # Errors
    /// Fails when `path` has coordinates that are not finite.
    pub fn draw_path(&mut self, path: &PdfPath, paint: &PathPaint) -> WriteResult<()> {
        todo!(
            "emit the paint, the path (quadratic curves raised to cubic) and the painting operator"
        )
    }

    /// Draws `text` with its first baseline starting at `origin`, and marks its glyphs as
    /// used so they are kept when the font is subset.
    ///
    /// # Errors
    /// Fails when the text was shaped with a font of another document.
    pub fn draw_text(
        &mut self,
        text: &ShapedText,
        origin: Point,
        color: &ColorSpec,
    ) -> WriteResult<()> {
        todo!("emit BT, Tf, Tm, TJ and ET")
    }

    /// Draws `image` stretched over `bounds`.
    pub fn draw_image(&mut self, image: ObjectRef<ImageXObject>, bounds: &Rect) {
        todo!("map the unit square onto the bounds and emit Do")
    }

    /// Draws a form XObject with its coordinate system mapped through `matrix`.
    pub fn draw_form(&mut self, form: ObjectRef<FormXObject>, matrix: &Transform) {
        todo!("emit cm and Do between q and Q")
    }

    /// Paints `gradient` over the current clip.
    pub fn draw_gradient(&mut self, gradient: ObjectRef<Gradient>) {
        todo!("name the shading and emit sh")
    }

    /// Runs `draw` with its output on an optional-content layer.
    ///
    /// # Errors
    /// Propagates the failure of `draw`.
    pub fn on_layer(
        &mut self,
        layer: ObjectRef<Layer>,
        draw: impl FnOnce(&mut ContentCanvas<'_>) -> WriteResult<()>,
    ) -> WriteResult<()> {
        todo!("wrap draw in /OC BDC and EMC")
    }

    /// Runs `draw` with its output as content of a structure element, for tagged PDF.
    ///
    /// # Errors
    /// Propagates the failure of `draw`.
    pub fn tagged(
        &mut self,
        element: StructureElementId,
        draw: impl FnOnce(&mut ContentCanvas<'_>) -> WriteResult<()>,
    ) -> WriteResult<()> {
        todo!("allocate an MCID, attach it to the element and wrap draw in BDC and EMC")
    }

    /// Runs `draw` with its output marked as decoration that is not part of the document's
    /// logical content, such as page numbers and rules.
    ///
    /// # Errors
    /// Propagates the failure of `draw`.
    pub fn artifact(
        &mut self,
        draw: impl FnOnce(&mut ContentCanvas<'_>) -> WriteResult<()>,
    ) -> WriteResult<()> {
        todo!("wrap draw in /Artifact BMC and EMC")
    }
}
