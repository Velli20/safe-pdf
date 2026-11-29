//! Overprint simulation: which paints keep the colorants they leave unpainted.
//!
//! Backends composite in RGB, so the colorants beneath a paint cannot be kept one by one.
//! A paint that overprints composites with the Darken blend mode instead, which keeps
//! what lies beneath wherever the paint is lighter, as an unpainted colorant would.
use pdf_color_space::color_space::ColorSpace;
use pdf_graphics::{BlendMode, OverprintMode};
use pdf_resources::pattern::Pattern;

use crate::{canvas_state::CanvasState, current_color::PaintTarget};

/// The overprint parameters of the graphics state (`OP`, `op` and `OPM`).
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct Overprint {
    /// Whether strokes overprint (`OP`).
    pub(crate) stroke: bool,
    /// Whether all other painting overprints (`op`).
    pub(crate) fill: bool,
    /// How DeviceCMYK components of zero are treated while overprint is on (`OPM`).
    pub(crate) mode: OverprintMode,
}

impl Overprint {
    /// Returns whether painting operations of `target` overprint.
    const fn enabled(self, target: PaintTarget) -> bool {
        match target {
            PaintTarget::Stroke => self.stroke,
            PaintTarget::Fill => self.fill,
        }
    }
}

impl CanvasState {
    /// Returns whether painting `target`'s current color or pattern overprints.
    ///
    /// A DeviceCMYK color overprints only in the nonzero overprint mode and when one of
    /// its components is zero. A shading pattern overprints by the shading's color space;
    /// a tiling pattern's cell paints with its own graphics state.
    pub(crate) fn overprints(&self, target: PaintTarget) -> bool {
        let current = self.current_color(target);
        match current.pattern.as_deref() {
            Some(Pattern::Shading { shading, .. }) => shading
                .color_space()
                .is_some_and(|space| self.overprints_space(target, space)),
            Some(Pattern::Tiling { .. }) => false,
            None => match &current.space {
                ColorSpace::DeviceCMYK => {
                    current.zero_component
                        && self.overprint.mode == OverprintMode::Nonzero
                        && self.overprint_applies(target)
                }
                space => self.overprints_space(target, space),
            },
        }
    }

    /// Returns whether painting colors computed in `space`, such as an image's samples or
    /// a shading's, overprints for `target`; the overprint mode does not apply to them.
    pub(crate) fn overprints_space(&self, target: PaintTarget, space: &ColorSpace) -> bool {
        space.leaves_other_colorants() && self.overprint_applies(target)
    }

    /// Returns the blend mode a paint composites with: Darken when it `overprints`,
    /// otherwise the graphics state's blend mode.
    pub(crate) const fn paint_blend_mode(&self, overprints: bool) -> Option<BlendMode> {
        if overprints {
            Some(BlendMode::Darken)
        } else {
            self.paint.blend_mode
        }
    }

    /// Returns whether overprint is on for `target` and no blend mode other than Normal
    /// takes over the compositing.
    fn overprint_applies(&self, target: PaintTarget) -> bool {
        self.overprint.enabled(target)
            && self
                .paint
                .blend_mode
                .is_none_or(|mode| matches!(mode, BlendMode::Normal | BlendMode::Unknown))
    }
}
