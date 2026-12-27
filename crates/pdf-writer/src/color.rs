//! Colors and the color spaces they are given in.

use std::slice;

use pdf_color_space::{device_color::DeviceColor, icc_profile::IccProfile, spot_color::SpotColor};
use pdf_content_stream_operators::color_operators::{ColorComponents, ColorOperands};
use pdf_graphics::color::Color;
use pdf_object_reader::{object_variant::ObjectVariant, pdf_name::PdfName};
use pdf_object_writer::ObjectRef;

use crate::{pattern::TilingPattern, resource_builder::ResourceBuilder};

/// A color to fill or stroke with. Opacity is part of the graphics state instead.
#[derive(Debug, Clone, PartialEq)]
pub enum ColorSpec {
    /// Device gray, from 0 (black) to 1 (white).
    Gray(f32),
    /// Device RGB, each component from 0 to 1.
    Rgb([f32; 3]),
    /// Device CMYK, each component from 0 to 1.
    Cmyk([f32; 4]),
    /// A color defined by an ICC profile.
    Icc {
        /// The profile.
        profile: ObjectRef<IccProfile>,
        /// One value per profile component.
        components: Vec<f32>,
    },
    /// A tint of a named ink.
    Spot {
        /// The ink.
        ink: ObjectRef<SpotColor>,
        /// The amount of ink, from 0 to 1.
        tint: f32,
    },
    /// A repeating pattern.
    Tiling(ObjectRef<TilingPattern>),
}

/// The color without its opacity.
impl From<Color> for ColorSpec {
    fn from(color: Color) -> Self {
        Self::Rgb([color.r, color.g, color.b])
    }
}

/// What a color is used for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ColorUse {
    /// Filling interiors.
    Fill,
    /// Stroking outlines.
    Stroke,
}

/// A color as the operands of the operators that select it.
pub(crate) struct SelectedColor {
    /// The name of its color space.
    pub(crate) space: PdfName,
    /// Its components or pattern.
    pub(crate) operands: ColorOperands,
}

impl ColorSpec {
    /// Names what the color uses in `resources` and returns the operands that select it.
    pub(crate) fn select(&self, resources: &mut ResourceBuilder) -> SelectedColor {
        let space = match self {
            Self::Gray(_) => PdfName::from(DeviceColor::Gray.name()),
            Self::Rgb(_) => PdfName::from(DeviceColor::Rgb.name()),
            Self::Cmyk(_) => PdfName::from(DeviceColor::Cmyk.name()),
            Self::Icc { profile, .. } => resources.name(*profile),
            Self::Spot { ink, .. } => resources.name(*ink),
            Self::Tiling(_) => PdfName::from(b"Pattern"),
        };
        let pattern = match self {
            Self::Tiling(pattern) => Some(resources.name(*pattern)),
            _ => None,
        };
        SelectedColor {
            space,
            operands: ColorOperands {
                components: ColorComponents::from(self.components()),
                pattern,
            },
        }
    }

    /// The color's values in its color space; none for a pattern.
    pub(crate) fn components(&self) -> &[f32] {
        match self {
            Self::Gray(gray) => slice::from_ref(gray),
            Self::Rgb(components) => components,
            Self::Cmyk(components) => components,
            Self::Icc { components, .. } => components,
            Self::Spot { tint, .. } => slice::from_ref(tint),
            Self::Tiling(_) => &[],
        }
    }

    /// The color space as an object, or `None` for a pattern.
    pub(crate) fn space(&self) -> Option<ObjectVariant> {
        match self {
            Self::Gray(_) => Some(ObjectVariant::name_from_bytes(DeviceColor::Gray.name())),
            Self::Rgb(_) => Some(ObjectVariant::name_from_bytes(DeviceColor::Rgb.name())),
            Self::Cmyk(_) => Some(ObjectVariant::name_from_bytes(DeviceColor::Cmyk.name())),
            Self::Icc { profile, .. } => Some(ObjectVariant::Reference(profile.id())),
            Self::Spot { ink, .. } => Some(ObjectVariant::Reference(ink.id())),
            Self::Tiling(_) => None,
        }
    }
}
