//! Skia rendering using native state and locally scoped mask surfaces.

use pdf_canvas::{
    CanvasPath,
    canvas_backend::{CanvasBackend, Shader},
    error::PdfCanvasError,
    group_layer::GroupLayer,
    mask_layer::{CoverageTarget, MaskLayer},
    stroke_style::{StrokeStyle, device_stroke_width},
    tiling_shader::TilingShader,
};
use pdf_graphics::{
    BlendMode, DashPattern, Image, PathFillType, PixelFormat, color::Color, pdf_path::PathVerb,
    point::Point, size::Size, transform::Transform,
};
use pdf_shading::paint::ShadingSource;
use skia_safe::{SamplingOptions, TileMode, gradient_shader::GradientShaderColors};

/// Native allocation, conversion, and mask replay failures.
#[derive(Debug, thiserror::Error)]
pub enum SkiaCanvasBackendError {
    /// A checked native size conversion failed.
    #[error(transparent)]
    Integer(#[from] std::num::TryFromIntError),
    /// A pixel buffer could not be allocated.
    #[error(transparent)]
    Allocation(#[from] std::collections::TryReserveError),
    /// Portable pixel preparation failed.
    #[error(transparent)]
    Raster(#[from] pdf_image::ImageRasterError),
    /// Replaying mask content failed.
    #[error(transparent)]
    Canvas(#[from] PdfCanvasError),
    /// A native blender could not be created.
    #[error("failed to create {0} blender")]
    BlenderCreationFailed(String),
    #[error("failed to allocate raster surface for {kind} ({width}x{height})")]
    /// A native raster surface could not be allocated.
    SurfaceAllocationFailed {
        /// Purpose of the requested surface.
        kind: &'static str,
        /// Requested pixel width.
        width: u32,
        /// Requested pixel height.
        height: u32,
    },
    #[error("invalid image dimensions: {width}x{height}")]
    /// Image dimensions are empty or invalid.
    InvalidImageDimensions {
        /// Requested width, retained for diagnostics.
        width: usize,
        /// Requested height, retained for diagnostics.
        height: usize,
    },
    #[error("failed to decode image with encoding: {encoding}")]
    /// Image decoding or native pixel readback failed.
    ImageDecodeFailed {
        /// Decoder or readback operation that failed.
        encoding: &'static str,
    },
    #[error("failed to create skia raster image from data ({width}x{height})")]
    /// Native image creation failed for the prepared pixels.
    RasterImageCreationFailed {
        /// Requested width, retained for diagnostics.
        width: usize,
        /// Requested height, retained for diagnostics.
        height: usize,
    },
    #[error("failed to create shader: {shader}")]
    /// A native shader could not be constructed.
    ShaderCreationFailed {
        /// Shader kind that could not be prepared.
        shader: &'static str,
    },
    #[error("failed to create dash path effect")]
    /// A dash effect could not be constructed.
    DashPathEffectCreationFailed,
    #[error("stroke width is not finite")]
    /// The requested stroke width cannot be drawn.
    InvalidStrokeWidth,
}

impl From<SkiaCanvasBackendError> for PdfCanvasError {
    /// Converts this error at the canvas boundary while retaining its diagnostic.
    fn from(e: SkiaCanvasBackendError) -> Self {
        match e {
            SkiaCanvasBackendError::Canvas(error) => error,
            other => PdfCanvasError::BackendError(other.to_string()),
        }
    }
}

/// Turns a group's result painted over its backdrop (`src`) back into the result alone,
/// given the backdrop (`dst`), in premultiplied color.
///
/// The result over the backdrop is `src = Y + (1 − Y.a)·dst`, and the result's alpha
/// follows from the alphas, `1 − Y.a = (1 − src.a) / (1 − dst.a)`. Over an opaque
/// backdrop any share gives the same composite, so none is removed.
const REMOVE_BACKDROP: &str = "
half4 main(half4 src, half4 dst) {
    half rest = dst.a < 1.0 ? saturate((1.0 - src.a) / (1.0 - dst.a)) : 0.0;
    half4 removed = src - rest * dst;
    half alpha = saturate(removed.a);
    return half4(clamp(removed.rgb, 0.0, alpha), alpha);
}
";

/// Borrows a Skia surface; native canvas state remains the sole rendering-state stack.
pub struct SkiaCanvasBackend<'a> {
    /// Native rendering target owned by the caller.
    pub surface: &'a mut skia_safe::Surface,
    /// Logical device width.
    pub width: f32,
    /// Logical device height.
    pub height: f32,
}

/// Renders the cells intersecting one prepared repeat period into a Skia image.
///
/// The period is sampled at the backing density implied by `device_to_backing` and
/// returned with the local matrix that maps its pixels back into device space.
fn to_skia_tiling_image(
    pattern: &TilingShader,
    device_to_backing: &Transform,
) -> Result<(skia_safe::Image, skia_safe::Matrix), PdfCanvasError> {
    let plan = pattern.raster_plan(device_to_backing)?;
    let Size { width, height } = plan.size;
    let info = skia_safe::ImageInfo::new(
        (
            i32::try_from(width).map_err(SkiaCanvasBackendError::from)?,
            i32::try_from(height).map_err(SkiaCanvasBackendError::from)?,
        ),
        skia_safe::ColorType::RGBA8888,
        skia_safe::AlphaType::Unpremul,
        None,
    );
    let Some(mut surface) = skia_safe::surfaces::raster(&info, None, None) else {
        return Err(SkiaCanvasBackendError::SurfaceAllocationFailed {
            kind: "pattern",
            width,
            height,
        }
        .into());
    };

    let [step_x, step_y] = pattern.repeat_step();
    let mut tile_backend = SkiaCanvasBackend {
        surface: &mut surface,
        width: step_x,
        height: step_y,
    };
    for transform in pattern.cell_transforms() {
        tile_backend.surface.canvas().save();
        tile_backend.surface.canvas().concat(&to_skia_matrix(
            &plan.cell_to_pixel.post_concatenated(transform),
        ));
        let result = pattern.recording().replay(&mut tile_backend);
        tile_backend.surface.canvas().restore();
        result?;
    }
    let local = pattern
        .pattern_transform()
        .post_concatenated(&plan.cell_to_pixel.try_inverse()?);
    Ok((surface.image_snapshot(), to_skia_matrix(&local)))
}

/// Convert a PDF `Image` into a Skia `Image`.
///
/// Handles different color component configurations:
/// - 4 components (RGBA): Pass through directly.
/// - 3 components (RGB): Expand to RGBA with full alpha.
/// - 1 component (Grayscale): Use Gray8 format.
///
/// # Parameters
///
/// - `image`: PDF image descriptor containing pixel data, dimensions, optional
///   encoding, and optional soft mask.
///
/// # Returns
///
/// - A Skia `Image` ready to be drawn with `draw_image`/`draw_image_rect`.
fn to_skia_image(image: &Image) -> Result<skia_safe::Image, PdfCanvasError> {
    let width = image.width;
    let height = image.height;
    let pixel_format = image.pixel_format;

    if width == 0 || height == 0 {
        return Err(SkiaCanvasBackendError::InvalidImageDimensions { width, height }.into());
    }

    let color_type = match pixel_format {
        PixelFormat::RGBA8888 => skia_safe::ColorType::RGBA8888,
        PixelFormat::Gray8 => skia_safe::ColorType::Gray8,
        PixelFormat::Alpha8 => skia_safe::ColorType::Alpha8,
    };

    let image_info = skia_safe::ImageInfo::new(
        (width as i32, height as i32),
        color_type,
        skia_safe::AlphaType::Unpremul,
        None,
    );

    let pixel_data = skia_safe::Data::new_copy(&image.data);

    let row_bytes = width * image_info.bytes_per_pixel();
    skia_safe::images::raster_from_data(&image_info, pixel_data, row_bytes)
        .ok_or_else(|| SkiaCanvasBackendError::RasterImageCreationFailed { width, height }.into())
}

/// Resolves device-coordinate geometry into a Skia path.
///
/// Without `point_contours`, a subpath that closes right after its move-to is left open, so
/// Skia strokes nothing for it instead of a cap.
fn to_skia_path(
    pdf_path: &CanvasPath<'_>,
    point_contours: bool,
) -> Result<skia_safe::Path, PdfCanvasError> {
    let mut builder = skia_safe::PathBuilder::new();
    let mut after_move = false;
    for verb in pdf_path.verbs() {
        let verb = verb?;
        let is_point_close = after_move && matches!(verb, PathVerb::Close);
        after_move = matches!(verb, PathVerb::MoveTo { .. });
        if is_point_close && !point_contours {
            continue;
        }
        match &verb {
            PathVerb::MoveTo { x, y } => {
                builder.move_to((*x, *y));
            }
            PathVerb::LineTo { x, y } => {
                builder.line_to((*x, *y));
            }
            PathVerb::CubicTo {
                x1,
                y1,
                x2,
                y2,
                x3,
                y3,
            } => {
                builder.cubic_to((*x1, *y1), (*x2, *y2), (*x3, *y3));
            }
            PathVerb::Close => {
                builder.close();
            }
            PathVerb::QuadTo { x1, y1, x2, y2 } => {
                builder.quad_to((*x1, *y1), (*x2, *y2));
            }
        };
    }
    Ok(builder.detach())
}

/// Returns zero-length segments at the ends of open contours where a dash starts.
///
/// Skia's dash effect drops a dash that starts exactly where its contour ends, so its caps
/// are stroked from these segments instead. Returns `None` when no contour ends that way.
fn contour_end_dashes(
    path: &skia_safe::Path,
    dash_pattern: &DashPattern,
) -> Option<skia_safe::Path> {
    let mut builder = skia_safe::PathBuilder::new();
    for contour in skia_safe::ContourMeasureIter::new(path, false, None) {
        let length = contour.length();
        if contour.is_closed() || !dash_pattern.starts_dash_at(length) {
            continue;
        }
        if let Some((end, _)) = contour.pos_tan(length) {
            builder.move_to(end);
            builder.line_to(end);
        }
    }
    (!builder.is_empty()).then(|| builder.detach())
}

/// Converts a PDF Transform to a Skia Matrix.
fn to_skia_matrix(transform: &Transform) -> skia_safe::Matrix {
    skia_safe::Matrix::new_all(
        transform.sx,
        transform.kx,
        transform.tx,
        transform.ky,
        transform.sy,
        transform.ty,
        0.0,
        0.0,
        1.0,
    )
}

/// Converts a Skia matrix into a PDF transform, dropping any perspective components.
fn from_skia_matrix(matrix: &skia_safe::Matrix) -> Transform {
    Transform::from_row(
        matrix.scale_x(),
        matrix.skew_y(),
        matrix.skew_x(),
        matrix.scale_y(),
        matrix.translate_x(),
        matrix.translate_y(),
    )
}

/// Converts a PDF fill type to a Skia fill type.
fn to_skia_fill_type(fill_type: PathFillType) -> skia_safe::PathFillType {
    match fill_type {
        PathFillType::Winding => skia_safe::PathFillType::Winding,
        PathFillType::EvenOdd => skia_safe::PathFillType::EvenOdd,
    }
}

/// Maps PDF BlendMode to Skia BlendMode
fn to_skia_blend_mode(mode: BlendMode) -> skia_safe::BlendMode {
    match mode {
        BlendMode::Normal => skia_safe::BlendMode::SrcOver,
        BlendMode::Multiply => skia_safe::BlendMode::Multiply,
        BlendMode::Screen => skia_safe::BlendMode::Screen,
        BlendMode::Overlay => skia_safe::BlendMode::Overlay,
        BlendMode::Darken => skia_safe::BlendMode::Darken,
        BlendMode::Lighten => skia_safe::BlendMode::Lighten,
        BlendMode::ColorDodge => skia_safe::BlendMode::ColorDodge,
        BlendMode::ColorBurn => skia_safe::BlendMode::ColorBurn,
        BlendMode::HardLight => skia_safe::BlendMode::HardLight,
        BlendMode::SoftLight => skia_safe::BlendMode::SoftLight,
        BlendMode::Difference => skia_safe::BlendMode::Difference,
        BlendMode::Exclusion => skia_safe::BlendMode::Exclusion,
        BlendMode::Hue => skia_safe::BlendMode::Hue,
        BlendMode::Saturation => skia_safe::BlendMode::Saturation,
        BlendMode::Color => skia_safe::BlendMode::Color,
        BlendMode::Luminosity => skia_safe::BlendMode::Luminosity,
        BlendMode::DestinationIn => skia_safe::BlendMode::DstIn,
        BlendMode::Unknown => skia_safe::BlendMode::SrcOver,
    }
}

/// Creates a native shader from shared shading or tiling-pattern data.
///
/// `device_to_backing` is the canvas's current local-to-device matrix, used to
/// rasterize tiling periods at the density they are painted with.
fn to_skia_shader(
    shader: &Shader,
    device_to_backing: &Transform,
) -> Result<skia_safe::Shader, PdfCanvasError> {
    let (shader, name) = match shader {
        Shader::Shading(paint) => {
            let matrix = to_skia_matrix(&paint.transform);
            match &paint.source {
                ShadingSource::LinearGradient { start, end, stops } => (
                    skia_safe::Shader::linear_gradient(
                        (to_skia_point(*start), to_skia_point(*end)),
                        GradientShaderColors::Colors(&to_skia_colors(&stops.colors)),
                        Some(stops.positions.as_ref()),
                        TileMode::Clamp,
                        None,
                        Some(&matrix),
                    ),
                    "linear_gradient",
                ),
                ShadingSource::RadialGradient {
                    start,
                    start_radius,
                    end,
                    end_radius,
                    stops,
                } => (
                    skia_safe::Shader::two_point_conical_gradient(
                        to_skia_point(*start),
                        *start_radius,
                        to_skia_point(*end),
                        *end_radius,
                        GradientShaderColors::Colors(&to_skia_colors(&stops.colors)),
                        Some(stops.positions.as_ref()),
                        TileMode::Clamp,
                        None,
                        Some(&matrix),
                    ),
                    "two_point_conical_gradient",
                ),
                ShadingSource::RasterImage(image) => (
                    to_skia_image(image)?.to_shader(
                        (TileMode::Decal, TileMode::Decal),
                        SamplingOptions::default(),
                        Some(&matrix),
                    ),
                    "raster_image",
                ),
            }
        }
        Shader::TilingPatternImage(pattern) => {
            let (image, matrix) = to_skia_tiling_image(pattern, device_to_backing)?;
            (
                image.to_shader(
                    (TileMode::Repeat, TileMode::Repeat),
                    SamplingOptions::default(),
                    Some(&matrix),
                ),
                "tiling_pattern_image",
            )
        }
    };
    Ok(shader.ok_or(SkiaCanvasBackendError::ShaderCreationFailed { shader: name })?)
}

fn to_skia_point(point: Point) -> skia_safe::Point {
    skia_safe::Point::new(point.x, point.y)
}

fn to_skia_colors(colors: &[Color]) -> Vec<skia_safe::Color> {
    colors
        .iter()
        .map(|color| skia_safe::Color4f::new(color.r, color.g, color.b, color.a).to_color())
        .collect()
}

/// Creates a Skia Paint object for a given color and style.
fn make_paint(
    color: Color,
    style: skia_safe::paint::Style,
    width: Option<f32>,
    blend_mode: Option<BlendMode>,
) -> skia_safe::Paint {
    let mut paint = skia_safe::Paint::new(
        skia_safe::Color4f::new(color.r, color.g, color.b, color.a),
        None,
    );
    paint.set_anti_alias(true);
    paint.set_style(style);
    if let Some(w) = width {
        paint.set_stroke_width(w);
    }
    if let Some(mode) = blend_mode {
        paint.set_blend_mode(to_skia_blend_mode(mode));
    }
    paint
}

impl SkiaCanvasBackend<'_> {
    /// Fills `path` without anti-aliasing, snapped to the nearest pixel edges, when it is
    /// a rectangle aligned with the pixel grid, so thin bars stay solid and separate.
    /// Returns whether the path was such a rectangle.
    ///
    /// See [`pdf_graphics::rect::Rect::snapped_to_pixels`].
    fn fill_pixel_rect(
        &mut self,
        path: &CanvasPath<'_>,
        paint: &mut skia_safe::Paint,
    ) -> Result<bool, PdfCanvasError> {
        let canvas = self.surface.canvas();
        let to_pixels = from_skia_matrix(&canvas.local_to_device_as_3x3());
        let Some(rect) = path.axis_aligned_rect(&to_pixels)? else {
            return Ok(false);
        };
        let rect = rect.snapped_to_pixels();
        // The snapped edges are whole numbers, so rounding only changes the type.
        let pixels = skia_safe::Rect::new(rect.left, rect.top, rect.right, rect.bottom).round();
        paint.set_anti_alias(false);
        canvas.save();
        canvas.reset_matrix();
        canvas.draw_irect(pixels, paint);
        canvas.restore();
        Ok(true)
    }

    /// Strokes device-space geometry with `blend_mode` as Skia's compositing operation, in
    /// the style's stroke space when the CTM scales unevenly or shears.
    fn draw_stroke(
        &mut self,
        path: &CanvasPath<'_>,
        color: Color,
        line_width: f32,
        stroke_style: &StrokeStyle,
        shader: Option<&Shader>,
        blend_mode: Option<skia_safe::BlendMode>,
    ) -> Result<(), PdfCanvasError> {
        let to_pixels = from_skia_matrix(&self.surface.canvas().local_to_device_as_3x3());
        // Skia draws a zero-width stroke as a solid one-pixel hairline, but fades an
        // anti-aliased stroke thinner than a pixel. No stroke is drawn fainter than a pixel:
        // anything thinner becomes the hairline, which stays one device pixel wide under the
        // stroke transform, so its dashes are still measured in stroke space.
        let line_width = device_stroke_width(line_width, 0.0)
            .ok_or(SkiaCanvasBackendError::InvalidStrokeWidth)?;
        let line_width = if line_width < stroke_style.pixel_width(&to_pixels) {
            0.0
        } else {
            line_width
        };
        let stroke_space = stroke_style.stroke_space_path(path)?;
        // A single-point subpath has no direction, so only a round cap can mark it.
        let point_contours = stroke_style.line_cap == pdf_graphics::LineCap::Round;
        let sk_path = to_skia_path(stroke_space.as_ref().unwrap_or(path), point_contours)?;
        let mut paint = make_paint(
            color,
            skia_safe::paint::Style::Stroke,
            Some(line_width),
            None,
        );
        if let Some(mode) = blend_mode {
            paint.set_blend_mode(mode);
        }
        paint.set_stroke_cap(match stroke_style.line_cap {
            pdf_graphics::LineCap::Butt => skia_safe::paint::Cap::Butt,
            pdf_graphics::LineCap::Round => skia_safe::paint::Cap::Round,
            pdf_graphics::LineCap::Square => skia_safe::paint::Cap::Square,
        });
        paint.set_stroke_join(match stroke_style.line_join {
            pdf_graphics::LineJoin::Miter => skia_safe::paint::Join::Miter,
            pdf_graphics::LineJoin::Round => skia_safe::paint::Join::Round,
            pdf_graphics::LineJoin::Bevel => skia_safe::paint::Join::Bevel,
        });
        paint.set_stroke_miter(stroke_style.miter_limit);
        let mut end_dashes = None;
        if let Some(dash_pattern) = &stroke_style.dash_pattern {
            let effect = skia_safe::PathEffect::dash(&dash_pattern.intervals, dash_pattern.phase)
                .ok_or(SkiaCanvasBackendError::DashPathEffectCreationFailed)?;
            paint.set_path_effect(effect);
            if stroke_style.line_cap != pdf_graphics::LineCap::Butt {
                end_dashes = contour_end_dashes(&sk_path, dash_pattern);
            }
        }
        if let Some(shader_spec) = shader {
            let shader = to_skia_shader(shader_spec, &to_pixels)?;
            paint.set_shader(match &stroke_space {
                // Keep the shader in device space under the stroke transform.
                Some(_) => shader
                    .with_local_matrix(&to_skia_matrix(&stroke_style.transform.try_inverse()?)),
                None => shader,
            });
        }

        let canvas = self.surface.canvas();
        if stroke_space.is_some() {
            canvas.save();
            canvas.concat(&to_skia_matrix(&stroke_style.transform));
        }
        canvas.draw_path(&sk_path, &paint);
        if let Some(end_dashes) = end_dashes {
            // The dash effect would drop these zero-length dashes again.
            paint.set_path_effect(None);
            canvas.draw_path(&end_dashes, &paint);
        }
        if stroke_space.is_some() {
            canvas.restore();
        }
        Ok(())
    }
}

impl CanvasBackend for SkiaCanvasBackend<'_> {
    /// Fills the supplied device-space path using the requested paint and fill rule.
    fn fill_path(
        &mut self,
        path: &CanvasPath<'_>,
        fill_type: PathFillType,
        color: Color,
        shader: Option<&Shader>,
        blend_mode: Option<BlendMode>,
    ) -> Result<(), PdfCanvasError> {
        let mut paint = make_paint(color, skia_safe::paint::Style::Fill, None, blend_mode);
        if shader.is_none() && self.fill_pixel_rect(path, &mut paint)? {
            return Ok(());
        }
        let mut sk_path = to_skia_path(path, true)?;
        sk_path.set_fill_type(to_skia_fill_type(fill_type));
        if let Some(shader_spec) = shader {
            let mapping = from_skia_matrix(&self.surface.canvas().local_to_device_as_3x3());
            paint.set_shader(to_skia_shader(shader_spec, &mapping)?);
        }

        self.surface.canvas().draw_path(&sk_path, &paint);
        Ok(())
    }

    /// Strokes device-space geometry using the supplied width and stroke style, in the
    /// style's stroke space when the CTM scales unevenly or shears.
    fn stroke_path(
        &mut self,
        path: &CanvasPath<'_>,
        color: Color,
        line_width: f32,
        stroke_style: &StrokeStyle,
        shader: Option<&Shader>,
        blend_mode: Option<BlendMode>,
    ) -> Result<(), PdfCanvasError> {
        self.draw_stroke(
            path,
            color,
            line_width,
            stroke_style,
            shader,
            blend_mode.map(to_skia_blend_mode),
        )
    }

    /// Replaces the destination under the stroke by drawing it with `Src`, which blends
    /// with the destination only by coverage at the stroke's edges.
    fn knockout_stroke(
        &mut self,
        path: &CanvasPath<'_>,
        color: Color,
        line_width: f32,
        stroke_style: &StrokeStyle,
        shader: Option<&Shader>,
    ) -> Result<(), PdfCanvasError> {
        self.draw_stroke(
            path,
            color,
            line_width,
            stroke_style,
            shader,
            Some(skia_safe::BlendMode::Src),
        )
    }

    /// Returns the logical canvas width used by PDF painting.
    fn width(&self) -> f32 {
        self.width
    }

    /// Returns the logical canvas height used by PDF painting.
    fn height(&self) -> f32 {
        self.height
    }

    /// Intersects subsequent painting with the supplied device-space clipping path.
    fn set_clip_region(
        &mut self,
        path: &CanvasPath<'_>,
        mode: PathFillType,
    ) -> Result<(), PdfCanvasError> {
        let mut sk_path = to_skia_path(path, true)?;
        sk_path.set_fill_type(to_skia_fill_type(mode));
        self.surface.canvas().clip_path(&sk_path, None, Some(true));
        Ok(())
    }

    /// Saves the current clipping and drawing state for a matching restore.
    fn save(&mut self) -> Result<(), PdfCanvasError> {
        self.surface.canvas().save();
        Ok(())
    }

    /// Restores the most recently saved drawing state.
    fn restore(&mut self) -> Result<(), PdfCanvasError> {
        self.surface.canvas().restore();
        Ok(())
    }

    /// Draws decoded image pixels into the unit square mapped by `transform`.
    fn draw_image(
        &mut self,
        image: &Image,
        blend_mode: Option<BlendMode>,
        alpha: f32,
        transform: Transform,
    ) -> Result<(), PdfCanvasError> {
        if image.width == 0 || image.height == 0 {
            return Err(SkiaCanvasBackendError::InvalidImageDimensions {
                width: image.width,
                height: image.height,
            }
            .into());
        }

        let skia_image = to_skia_image(image)?;

        let mut paint = skia_safe::Paint::default();
        paint.set_alpha_f(alpha);
        if let Some(mode) = blend_mode {
            paint.set_blend_mode(to_skia_blend_mode(mode));
        }

        let canvas = self.surface.canvas();
        let unit_to_device =
            from_skia_matrix(&canvas.local_to_device_as_3x3()).post_concatenated(&transform);
        let sampling = if image.replicates_pixels(&unit_to_device) {
            skia_safe::SamplingOptions::new(
                skia_safe::FilterMode::Nearest,
                skia_safe::MipmapMode::None,
            )
        } else {
            skia_safe::SamplingOptions::new(
                skia_safe::FilterMode::Linear,
                skia_safe::MipmapMode::Nearest,
            )
        };

        canvas.save();
        canvas.concat(&to_skia_matrix(&transform));
        canvas.draw_image_rect_with_sampling_options(
            &skia_image,
            None,
            skia_safe::Rect::from_ltrb(0.0, 0.0, 1.0, 1.0),
            sampling,
            &paint,
        );
        canvas.restore();
        Ok(())
    }

    /// Keeps native layer state local and restores it explicitly after the callback returns.
    fn with_mask_layer<F>(
        &mut self,
        mask: &MaskLayer,
        paint_content: F,
    ) -> Result<(), PdfCanvasError>
    where
        F: FnOnce(&mut Self) -> Result<(), PdfCanvasError>,
    {
        self.paint_masked(
            mask,
            1.0,
            skia_safe::canvas::SaveLayerFlags::empty(),
            paint_content,
        )
    }

    /// Paints content into a transparent layer, or over a copy of the backdrop when
    /// [`GroupLayer::paints_over_backdrop`] holds, and composites it as `layer` describes.
    fn with_group_layer<F>(
        &mut self,
        layer: &GroupLayer,
        paint_content: F,
    ) -> Result<(), PdfCanvasError>
    where
        F: FnOnce(&mut Self) -> Result<(), PdfCanvasError>,
    {
        let canvas = self.surface.canvas();
        let parent = canvas.save_count();
        canvas.save();
        // Whole pixels keep the bounds from weighting the layer at its edges.
        if let Some(bounds) = &layer.bounds {
            let bounds = skia_safe::Rect::new(bounds.left, bounds.top, bounds.right, bounds.bottom);
            canvas.clip_irect(
                skia_safe::RoundOut::<skia_safe::IRect>::round_out(&bounds),
                skia_safe::ClipOp::Intersect,
            );
        }
        let result = self.paint_group(layer, paint_content);
        self.surface.canvas().restore_to_count(parent);
        result
    }
}

impl SkiaCanvasBackend<'_> {
    /// Paints a group within the current clip and composites it as `layer` describes.
    fn paint_group<F>(&mut self, layer: &GroupLayer, paint_content: F) -> Result<(), PdfCanvasError>
    where
        F: FnOnce(&mut Self) -> Result<(), PdfCanvasError>,
    {
        let alpha = layer.alpha.clamp(0.0, 1.0);
        let mask = layer.mask.as_ref().filter(|mask| !mask.is_passthrough());
        if layer.paints_over_backdrop() {
            return self.paint_over_backdrop(alpha, mask, paint_content);
        }
        let transparent = skia_safe::canvas::SaveLayerFlags::empty();
        match (mask, layer.blend_mode) {
            // Coverage and opacity both scale a source-over layer, so one layer applies both.
            (Some(mask), None) => self.paint_masked(mask, alpha, transparent, paint_content),
            (mask, blend_mode) => {
                let mut paint = skia_safe::Paint::default();
                paint.set_alpha_f(alpha);
                if let Some(mode) = blend_mode {
                    paint.set_blend_mode(to_skia_blend_mode(mode));
                }
                self.paint_layer(&paint, transparent, |backend| match mask {
                    Some(mask) => backend.paint_masked(mask, 1.0, transparent, paint_content),
                    None => paint_content(backend),
                })
            }
        }
    }

    /// Paints content into a layer created with `flags`, keeps it only where `mask`
    /// covers it, weighted by `alpha`, and composites it source-over.
    fn paint_masked<F>(
        &mut self,
        mask: &MaskLayer,
        alpha: f32,
        flags: skia_safe::canvas::SaveLayerFlags,
        paint_content: F,
    ) -> Result<(), PdfCanvasError>
    where
        F: FnOnce(&mut Self) -> Result<(), PdfCanvasError>,
    {
        if mask.is_passthrough() {
            return paint_content(self);
        }
        let canvas = self.surface.canvas();
        let mask_to_device =
            from_skia_matrix(&canvas.local_to_device_as_3x3()).post_concatenated(mask.transform());
        let mask_bounds =
            skia_safe::Rect::from_wh(mask.recording().width(), mask.recording().height());
        let (device_bounds, _) = to_skia_matrix(&mask_to_device).map_rect(mask_bounds);
        // Content outside the visible mask bounds cannot show, so nothing is painted.
        let Some(region) = canvas.device_clip_bounds().and_then(|clip| {
            skia_safe::IRect::intersect(&clip, &skia_safe::RoundOut::round_out(&device_bounds))
        }) else {
            return Ok(());
        };
        let origin = skia_safe::Rect::from(region);
        // Coverage is sampled at destination density so scaled-up masks keep their detail.
        let mut raster = MaskRaster {
            size: Size::new(region.width(), region.height()),
            mask_to_pixel: Transform::from_translate(-origin.left, -origin.top)
                .post_concatenated(&mask_to_device),
        };
        let coverage = mask.render_coverage(&mut raster)?;
        let canvas = self.surface.canvas();
        let parent = canvas.save_count();
        canvas.save();
        let mapping = canvas.local_to_device();
        canvas.concat(&to_skia_matrix(mask.transform()));
        canvas.clip_rect(mask_bounds, skia_safe::ClipOp::Intersect, None);
        canvas.set_matrix(&mapping);
        canvas.save_layer(&skia_safe::canvas::SaveLayerRec::default().flags(flags));
        let layer = canvas.save_count();
        // Protect the initial clip so failed painting can be discarded in its entirety.
        canvas.save();
        let result = paint_content(self);
        let canvas = self.surface.canvas();
        canvas.restore_to_count(layer);
        if result.is_ok() {
            canvas.reset_matrix();
            let mut paint = skia_safe::Paint::default();
            paint.set_blend_mode(skia_safe::BlendMode::DstIn);
            paint.set_alpha_f(alpha);
            canvas.draw_image(coverage, (origin.left, origin.top), Some(&paint));
        } else {
            canvas.clear(skia_safe::Color::TRANSPARENT);
        }
        canvas.restore_to_count(parent);
        result
    }

    /// Paints content over a copy of the pixels beneath it, then replaces them with
    /// `k·G + (1 − k)·B`, where `G` is the painted result, `B` the backdrop and `k` the
    /// `alpha` times the coverage of `mask`.
    ///
    /// The backdrop is unchanged wherever nothing is painted, whether or not it is
    /// opaque.
    fn paint_over_backdrop<F>(
        &mut self,
        alpha: f32,
        mask: Option<&MaskLayer>,
        paint_content: F,
    ) -> Result<(), PdfCanvasError>
    where
        F: FnOnce(&mut Self) -> Result<(), PdfCanvasError>,
    {
        let backdrop = skia_safe::canvas::SaveLayerFlags::INIT_WITH_PREVIOUS;
        match mask {
            // Source-over weights the backdrop by the layer's own alpha, which already
            // includes the backdrop, so the backdrop is removed before masking.
            Some(mask) => self.paint_masked(mask, alpha, backdrop, |backend| {
                backend.remove_backdrop(paint_content)
            }),
            // An opaque result starting from the backdrop composites back unchanged.
            None if alpha >= 1.0 => paint_content(self),
            None => {
                let interpolate =
                    skia_safe::Blender::arithmetic(0.0, alpha, 1.0 - alpha, 0.0, true).ok_or(
                        SkiaCanvasBackendError::BlenderCreationFailed("arithmetic".into()),
                    )?;
                let mut paint = skia_safe::Paint::default();
                paint.set_blender(interpolate);
                self.paint_layer(&paint, backdrop, paint_content)
            }
        }
    }

    /// Paints content over a copy of the pixels beneath it, then leaves in their place
    /// what an isolated layer would hold: the result with the backdrop removed.
    ///
    /// Compositing that source-over onto the backdrop restores the painted result, so
    /// masking it weights the result against the backdrop by the coverage.
    fn remove_backdrop<F>(&mut self, paint_content: F) -> Result<(), PdfCanvasError>
    where
        F: FnOnce(&mut Self) -> Result<(), PdfCanvasError>,
    {
        let blender = skia_safe::RuntimeEffect::make_for_blender(REMOVE_BACKDROP, None)
            .map_err(SkiaCanvasBackendError::BlenderCreationFailed)?
            .make_blender(skia_safe::Data::new_empty(), None)
            .ok_or(SkiaCanvasBackendError::BlenderCreationFailed(
                "backdrop removal".into(),
            ))?;
        let mut paint = skia_safe::Paint::default();
        paint.set_blender(blender);
        self.paint_layer(
            &paint,
            skia_safe::canvas::SaveLayerFlags::INIT_WITH_PREVIOUS,
            paint_content,
        )
    }

    /// Paints content into a layer created with `flags`, composited with `paint`.
    ///
    /// Painting failures discard the layer.
    fn paint_layer<F>(
        &mut self,
        paint: &skia_safe::Paint,
        flags: skia_safe::canvas::SaveLayerFlags,
        paint_content: F,
    ) -> Result<(), PdfCanvasError>
    where
        F: FnOnce(&mut Self) -> Result<(), PdfCanvasError>,
    {
        let canvas = self.surface.canvas();
        let parent = canvas.save_count();
        canvas.save_layer(
            &skia_safe::canvas::SaveLayerRec::default()
                .paint(paint)
                .flags(flags),
        );
        // Protect the initial clip so failed painting can be discarded in its entirety.
        canvas.save();
        let result = paint_content(self);
        let canvas = self.surface.canvas();
        if result.is_err() {
            canvas.restore_to_count(parent.saturating_add(1));
            canvas.clear(skia_safe::Color::TRANSPARENT);
        }
        canvas.restore_to_count(parent);
        result
    }
}

/// Rasterizes mask coverage over one region of the destination's native pixels.
struct MaskRaster {
    /// Native pixel dimensions of the destination region.
    size: Size<i32>,
    /// Mask coordinates to the region's native pixels.
    mask_to_pixel: Transform,
}

impl CoverageTarget for MaskRaster {
    type Raster = skia_safe::Image;

    /// Renders native coverage before any content layer is opened on the destination.
    fn replay_mask(&mut self, mask: &MaskLayer) -> Result<Self::Raster, PdfCanvasError> {
        let Size { width, height } = self.size;
        let info = if mask.needs_processing() {
            skia_safe::ImageInfo::new(
                (width, height),
                skia_safe::ColorType::RGBA8888,
                skia_safe::AlphaType::Premul,
                None,
            )
        } else {
            skia_safe::ImageInfo::new_a8((width, height))
        };
        let mut surface = skia_safe::surfaces::raster(&info, None, None).ok_or(
            SkiaCanvasBackendError::SurfaceAllocationFailed {
                kind: "mask",
                width: u32::try_from(width).map_err(SkiaCanvasBackendError::from)?,
                height: u32::try_from(height).map_err(SkiaCanvasBackendError::from)?,
            },
        )?;
        let mask_width = mask.recording().width();
        let mask_height = mask.recording().height();
        let canvas = surface.canvas();
        canvas.concat(&to_skia_matrix(&self.mask_to_pixel));
        // Mask content outside the group bounds contributes no coverage.
        canvas.clip_rect(
            skia_safe::Rect::from_wh(mask_width, mask_height),
            skia_safe::ClipOp::Intersect,
            None,
        );
        let mut backend = SkiaCanvasBackend {
            surface: &mut surface,
            width: mask_width,
            height: mask_height,
        };
        mask.recording().replay(&mut backend)?;
        Ok(surface.image_snapshot())
    }

    fn read(&mut self, raster: Self::Raster) -> Result<Image, PdfCanvasError> {
        let (width, height) = (raster.width(), raster.height());
        let (w, h) = (
            usize::try_from(width).map_err(SkiaCanvasBackendError::from)?,
            usize::try_from(height).map_err(SkiaCanvasBackendError::from)?,
        );
        let rgba_info = skia_safe::ImageInfo::new(
            (width, height),
            skia_safe::ColorType::RGBA8888,
            skia_safe::AlphaType::Unpremul,
            None,
        );
        let mut pixels = pdf_image::raster::pixel_buffer(w, h, 4)?;
        pixels.resize(rgba_info.compute_min_byte_size(), 0);
        if !raster.read_pixels(
            &rgba_info,
            &mut pixels,
            rgba_info.min_row_bytes(),
            (0, 0),
            skia_safe::image::CachingHint::Allow,
        ) {
            return Err(SkiaCanvasBackendError::ImageDecodeFailed {
                encoding: "mask read_pixels",
            }
            .into());
        }
        Ok(Image {
            data: pixels.into(),
            width: w,
            height: h,
            pixel_format: PixelFormat::RGBA8888,
            interpolate: false,
        })
    }

    /// Keeps only the coverage alpha, which is all the destination-in composite samples.
    fn upload(&mut self, image: &Image) -> Result<Self::Raster, PdfCanvasError> {
        let (width, height) = (
            i32::try_from(image.width).map_err(SkiaCanvasBackendError::from)?,
            i32::try_from(image.height).map_err(SkiaCanvasBackendError::from)?,
        );
        let mut alpha = Vec::new();
        alpha.try_reserve_exact(image.data.len() / 4)?;
        alpha.extend(
            image
                .data
                .as_chunks::<4>()
                .0
                .iter()
                .map(|&[_, _, _, alpha]| alpha),
        );
        skia_safe::images::raster_from_data(
            &skia_safe::ImageInfo::new_a8((width, height)),
            skia_safe::Data::new_copy(&alpha),
            image.width,
        )
        .ok_or_else(|| {
            SkiaCanvasBackendError::RasterImageCreationFailed {
                width: image.width,
                height: image.height,
            }
            .into()
        })
    }
}

#[cfg(test)]
mod tests {
    use pdf_canvas::CanvasPath;
    use pdf_graphics::BlendMode;

    use super::to_skia_blend_mode;

    /// Produces solid mask coverage with independently supplied logical dimensions.
    fn mask(width: f32, height: f32) -> pdf_canvas::mask_layer::MaskLayer {
        use pdf_canvas::{
            canvas_backend::CanvasBackend, mask_layer::MaskLayer, recording_canvas::RecordingCanvas,
        };
        use pdf_graphics::{
            MaskMode, PathFillType, color::Color, pdf_path::PdfPath, rect::Rect,
            transform::Transform,
        };
        let mut recording = RecordingCanvas::new(width, height);
        recording
            .fill_path(
                &CanvasPath::device(&PdfPath::from(&Rect::new(width, height))),
                PathFillType::Winding,
                Color::from_rgb(1.0, 1.0, 1.0),
                None,
                None,
            )
            .unwrap();
        MaskLayer::new(
            std::sync::Arc::new(recording),
            Transform::identity(),
            MaskMode::Alpha,
            None,
        )
        .unwrap()
    }
    /// Reads a native pixel without relying on screenshot comparison tolerances.
    fn pixel(surface: &mut skia_safe::Surface, x: i32, y: i32) -> [u8; 4] {
        let info = skia_safe::ImageInfo::new(
            (1, 1),
            skia_safe::ColorType::RGBA8888,
            skia_safe::AlphaType::Unpremul,
            None,
        );
        let mut bytes = [0; 4];
        assert!(surface.image_snapshot().read_pixels(
            &info,
            &mut bytes,
            4,
            (x, y),
            skia_safe::image::CachingHint::Disallow
        ));
        bytes
    }
    /// Failure discards all content despite a narrowed clip, preserving the native parent count.
    #[test]
    fn callback_failure_restores_original_clip_and_native_state() {
        use pdf_canvas::{canvas_backend::CanvasBackend, error::PdfCanvasError};
        use pdf_graphics::{PathFillType, color::Color, pdf_path::PdfPath, rect::Rect};
        let mut surface = skia_safe::surfaces::raster_n32_premul((16, 16)).unwrap();
        surface.canvas().clear(skia_safe::Color::WHITE);
        let count = surface.canvas().save_count();
        let mut backend = super::SkiaCanvasBackend {
            surface: &mut surface,
            width: 16.0,
            height: 16.0,
        };
        let result = backend.with_mask_layer(&mask(16.0, 16.0), |backend| {
            backend.fill_path(
                &CanvasPath::device(&PdfPath::from(&Rect::new(16.0, 16.0))),
                PathFillType::Winding,
                Color::from_rgb(1.0, 0.0, 0.0),
                None,
                None,
            )?;
            backend.set_clip_region(
                &CanvasPath::device(&PdfPath::from(&Rect::new(2.0, 2.0))),
                PathFillType::Winding,
            )?;
            Err(PdfCanvasError::CurrentPointRequired)
        });
        assert!(matches!(result, Err(PdfCanvasError::CurrentPointRequired)));
        assert_eq!(backend.surface.canvas().save_count(), count);
        assert_eq!(pixel(backend.surface, 1, 1), [255, 255, 255, 255]);
        assert_eq!(pixel(backend.surface, 12, 12), [255, 255, 255, 255]);
        backend
            .with_mask_layer(&mask(16.0, 16.0), |backend| {
                backend.fill_path(
                    &CanvasPath::device(&PdfPath::from(&Rect::new(16.0, 16.0))),
                    PathFillType::Winding,
                    Color::from_rgb(0.0, 0.0, 1.0),
                    None,
                    None,
                )
            })
            .unwrap();
        assert_eq!(pixel(backend.surface, 12, 12), [0, 0, 255, 255]);
        assert_eq!(backend.surface.canvas().save_count(), count);
    }

    #[test]
    /// Verifies that unknown blend mode uses normal compositing.
    fn unknown_blend_mode_uses_normal_compositing() {
        assert_eq!(
            to_skia_blend_mode(BlendMode::Unknown),
            skia_safe::BlendMode::SrcOver
        );
    }
}
