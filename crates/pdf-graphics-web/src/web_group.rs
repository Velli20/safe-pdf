//! Group rendering: content is painted on a full backing-size surface, then composited
//! onto its parent as one object.

use crate::{
    error::WebResult,
    surface::Surface,
    web_canvas_backend::{SavedContext, WebCanvasBackend},
    web_mask::composite_surface,
    web_paint,
};
use pdf_canvas::{error::PdfCanvasError, mask_layer::MaskLayer};
use pdf_graphics::{BlendMode, rect::Rect, transform::Transform};
use web_sys::{CanvasRenderingContext2d, HtmlCanvasElement};

/// A group's isolated child canvas, owned as one rendering operation.
///
/// Construction installs inherited clips before the callback can run. Consuming
/// paint() composites only successful, balanced content, then resets and recycles
/// the surface even when the callback returns an error.
pub(crate) struct IsolatedGroup<'a> {
    parent: &'a WebCanvasBackend,
    backend: WebCanvasBackend,
    content: Surface,
}

impl<'a> IsolatedGroup<'a> {
    pub(crate) fn new(parent: &'a WebCanvasBackend) -> WebResult<Self> {
        let content = parent.surfaces.acquire(parent.viewport.backing_size())?;
        let backend = parent.isolated_on(&content)?;
        Ok(Self {
            parent,
            backend,
            content,
        })
    }

    /// Paints the group, then composites it with `alpha` and `blend_mode`.
    pub(crate) fn paint<F>(
        self,
        alpha: f32,
        blend_mode: Option<&BlendMode>,
        paint: F,
    ) -> Result<(), PdfCanvasError>
    where
        F: FnOnce(&mut WebCanvasBackend) -> Result<(), PdfCanvasError>,
    {
        let Self {
            parent,
            backend,
            content,
        } = self;
        let result = {
            let mut backend = backend;
            paint(&mut backend).and_then(|()| backend.finish_page().map_err(Into::into))
        };
        let result = result.and_then(|()| {
            composite_surface(
                &parent.context,
                &content,
                alpha,
                web_paint::blend(blend_mode),
            )
            .map_err(Into::into)
        });
        // The child backend is gone before the canvas is reset for reuse.
        parent.surfaces.recycle(content);
        result
    }
}

/// A non-isolated group's child canvas, starting from a copy of its parent's pixels.
///
/// Construction copies the backdrop within the group's region, then installs inherited
/// clips and the mask bounds before the callback can run. Consuming paint() replaces the
/// parent's region with an interpolation between the backdrop and the content, weighted
/// by the alpha constant and the mask coverage, so the backdrop is unchanged wherever
/// nothing was painted.
pub(crate) struct BackdropGroup<'a> {
    parent: &'a WebCanvasBackend,
    backend: WebCanvasBackend,
    content: Surface,
    coverage: Option<Surface>,
    region: Region,
}

impl<'a> BackdropGroup<'a> {
    /// Prepares a group whose content stays within `bounds`, or returns `None` when no
    /// backing pixel lies within them.
    ///
    /// The copy is taken before any clip is installed: copying through an anti-aliased
    /// clip would weaken the backdrop along the clip's edges.
    pub(crate) fn new(
        parent: &'a WebCanvasBackend,
        mask: Option<&MaskLayer>,
        bounds: Option<&Rect>,
    ) -> Result<Option<Self>, PdfCanvasError> {
        let Some(region) = Region::within(parent, bounds) else {
            return Ok(None);
        };
        let coverage = mask.map(|mask| parent.mask_coverage(mask)).transpose()?;
        let content = match parent.surfaces.acquire(parent.viewport.backing_size()) {
            Ok(content) => content,
            Err(error) => {
                if let Some(coverage) = coverage {
                    parent.surfaces.recycle(coverage);
                }
                return Err(error.into());
            }
        };
        let backend = region
            .draw(content.context(), parent.canvas(), 1.0, "source-over")
            .and_then(|()| match mask {
                Some(mask) => parent.isolated_within_mask(&content, mask),
                None => parent.isolated_on(&content),
            });
        match backend {
            Ok(backend) => Ok(Some(Self {
                parent,
                backend,
                content,
                coverage,
                region,
            })),
            Err(error) => {
                parent.surfaces.recycle(content);
                if let Some(coverage) = coverage {
                    parent.surfaces.recycle(coverage);
                }
                Err(error.into())
            }
        }
    }

    /// Paints the group, then interpolates the parent towards it by `alpha` and the
    /// mask coverage.
    pub(crate) fn paint<F>(self, alpha: f32, paint: F) -> Result<(), PdfCanvasError>
    where
        F: FnOnce(&mut WebCanvasBackend) -> Result<(), PdfCanvasError>,
    {
        let Self {
            parent,
            backend,
            content,
            coverage,
            region,
        } = self;
        let result = {
            let mut backend = backend;
            paint(&mut backend).and_then(|()| backend.finish_surface().map_err(Into::into))
        };
        let result = result.and_then(|()| {
            region
                .interpolate(parent, &content, coverage.as_ref(), alpha)
                .map_err(Into::into)
        });
        // The child backend is gone before either canvas is reset for reuse.
        parent.surfaces.recycle(content);
        if let Some(coverage) = coverage {
            parent.surfaces.recycle(coverage);
        }
        result
    }
}

/// Whole backing pixels a group may change, clamped to the backing surface.
struct Region {
    /// Left edge in backing pixels.
    x: f64,
    /// Top edge in backing pixels.
    y: f64,
    /// Width in backing pixels.
    width: f64,
    /// Height in backing pixels.
    height: f64,
}

impl Region {
    /// Returns the backing pixels covering device-space `bounds`, or the whole backing
    /// surface without bounds, or `None` when the bounds miss the surface.
    fn within(parent: &WebCanvasBackend, bounds: Option<&Rect>) -> Option<Self> {
        let size = parent.viewport.backing_size();
        let (width, height) = (f64::from(size.width), f64::from(size.height));
        let (left, top, right, bottom) = match bounds {
            Some(bounds) => {
                let pixels = parent.viewport.device_to_backing().map_rect(bounds);
                (
                    f64::from(pixels.left).floor().max(0.0),
                    f64::from(pixels.top).floor().max(0.0),
                    f64::from(pixels.right).ceil().min(width),
                    f64::from(pixels.bottom).ceil().min(height),
                )
            }
            None => (0.0, 0.0, width, height),
        };
        (right > left && bottom > top).then_some(Self {
            x: left,
            y: top,
            width: right - left,
            height: bottom - top,
        })
    }

    /// Composites this region of a backing-size `source` onto the same region of
    /// `context` with a constant `alpha` and a native operation.
    fn draw(
        &self,
        context: &CanvasRenderingContext2d,
        source: &HtmlCanvasElement,
        alpha: f32,
        operation: &str,
    ) -> WebResult<()> {
        let _saved = SavedContext::new(context);
        web_paint::set_transform(context, &Transform::identity())?;
        context.set_global_alpha(f64::from(alpha.clamp(0.0, 1.0)));
        context.set_global_composite_operation(operation)?;
        context.draw_image_with_html_canvas_element_and_sw_and_sh_and_dx_and_dy_and_dw_and_dh(
            source,
            self.x,
            self.y,
            self.width,
            self.height,
            self.x,
            self.y,
            self.width,
            self.height,
        )?;
        Ok(())
    }

    /// Replaces the parent's pixels `B` in this region with `k * content + (1 - k) * B`,
    /// where `k` is `alpha` times the coverage, or `alpha` alone without a mask.
    fn interpolate(
        &self,
        parent: &WebCanvasBackend,
        content: &Surface,
        coverage: Option<&Surface>,
        alpha: f32,
    ) -> WebResult<()> {
        match coverage {
            Some(coverage) => {
                self.draw(content.context(), coverage.canvas(), 1.0, "destination-in")?;
                self.draw(&parent.context, coverage.canvas(), alpha, "destination-out")?;
            }
            None => {
                let context = &parent.context;
                let _saved = SavedContext::new(context);
                web_paint::set_transform(context, &Transform::identity())?;
                context.set_global_alpha(f64::from(alpha.clamp(0.0, 1.0)));
                context.set_global_composite_operation("destination-out")?;
                context.set_fill_style_str("#000");
                context.fill_rect(self.x, self.y, self.width, self.height);
            }
        }
        self.draw(&parent.context, content.canvas(), alpha, "lighter")
    }
}
