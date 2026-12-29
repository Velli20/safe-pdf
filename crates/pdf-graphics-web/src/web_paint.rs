//! Canvas paint setup and PDF compositing names.
use crate::{
    canvas_2d::CanvasContext,
    error::{WebCanvasBackendError as Error, WebResult},
};
use pdf_graphics::{BlendMode, color::Color, transform::Transform};

pub(crate) fn color_css(color: Color) -> WebResult<String> {
    if [color.r, color.g, color.b, color.a]
        .iter()
        .any(|v| !v.is_finite())
    {
        return Err(Error::InvalidInput("nonfinite color"));
    }
    Ok(css_rgba(color))
}

/// Formats `color` as a CSS `rgba()` value with 8-bit channels and its alpha clamped to
/// `[0.0, 1.0]`.
pub fn css_rgba(color: Color) -> String {
    let [r, g, b] = color.to_rgb8();
    format!("rgba({r},{g},{b},{})", color.a.clamp(0.0, 1.0))
}

pub(crate) fn blend(mode: Option<&BlendMode>) -> &'static str {
    match mode {
        None | Some(BlendMode::Normal | BlendMode::Unknown) => "source-over",
        Some(BlendMode::Multiply) => "multiply",
        Some(BlendMode::Screen) => "screen",
        Some(BlendMode::Overlay) => "overlay",
        Some(BlendMode::Darken) => "darken",
        Some(BlendMode::Lighten) => "lighten",
        Some(BlendMode::ColorDodge) => "color-dodge",
        Some(BlendMode::ColorBurn) => "color-burn",
        Some(BlendMode::HardLight) => "hard-light",
        Some(BlendMode::SoftLight) => "soft-light",
        Some(BlendMode::Difference) => "difference",
        Some(BlendMode::Exclusion) => "exclusion",
        Some(BlendMode::Hue) => "hue",
        Some(BlendMode::Saturation) => "saturation",
        Some(BlendMode::Color) => "color",
        Some(BlendMode::Luminosity) => "luminosity",
        Some(BlendMode::DestinationIn) => "destination-in",
    }
}

pub(crate) fn set_transform(context: &CanvasContext, t: &Transform) -> WebResult<()> {
    t.validate()?;
    context.set_transform(
        f64::from(t.sx),
        f64::from(t.ky),
        f64::from(t.kx),
        f64::from(t.sy),
        f64::from(t.tx),
        f64::from(t.ty),
    )?;
    Ok(())
}

/// Describes `t` as the matrix of a pattern.
pub(crate) fn matrix(t: &Transform) -> WebResult<web_sys::DomMatrix2dInit> {
    t.validate()?;
    let matrix = web_sys::DomMatrix2dInit::new();
    matrix.set_a(f64::from(t.sx));
    matrix.set_b(f64::from(t.ky));
    matrix.set_c(f64::from(t.kx));
    matrix.set_d(f64::from(t.sy));
    matrix.set_e(f64::from(t.tx));
    matrix.set_f(f64::from(t.ty));
    Ok(matrix)
}
