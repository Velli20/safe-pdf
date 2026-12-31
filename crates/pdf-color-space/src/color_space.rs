use std::sync::Arc;

use pdf_graphics::color::Color;

use crate::{
    cal_gray_color_space::CalGrayColorSpace, cal_rgb_color_space::CalRGBColorSpace,
    device_color::DeviceColor, device_n_color_space::DeviceNColorSpace, error::ColorSpaceError,
    icc_based_color_space::ICCBasedColorSpace, indexed_color_space::IndexedColorSpace,
    lab_color_space::LabColorSpace, separation_color_space::SeparationColorSpace,
};

/// A PDF color space.
///
/// The parameters of a space are shared, so cloning one never copies them.
#[derive(Debug, Clone)]
pub enum ColorSpace {
    /// Grayscale color space with a single component (0.0 = black, 1.0 = white).
    DeviceGray,
    /// RGB color space with three components (Red, Green, Blue).
    DeviceRGB,
    /// CMYK color space with four components (Cyan, Magenta, Yellow, Black).
    DeviceCMYK,
    /// Indexed (palette-based) color space.
    Indexed(Arc<IndexedColorSpace>),
    /// ICC profile-based color space.
    ICCBased(Arc<ICCBasedColorSpace>),
    /// Separation color space (single spot colorant).
    Separation(Arc<SeparationColorSpace>),
    /// CIE 1976 L*a*b* color space.
    Lab(Arc<LabColorSpace>),
    /// Calibrated Gray color space.
    CalGray(Arc<CalGrayColorSpace>),
    /// Calibrated RGB color space.
    CalRGB(Arc<CalRGBColorSpace>),
    /// DeviceN multi-colorant color space.
    DeviceN(Arc<DeviceNColorSpace>),
    /// Pattern color space. Painting uses a pattern resource, not
    /// plain color components. The optional inner space is the underlying color
    /// space for uncolored tiling patterns (e.g. `[/Pattern /DeviceGray]`).
    Pattern(Option<Arc<ColorSpace>>),
}

impl From<DeviceColor> for ColorSpace {
    fn from(color: DeviceColor) -> Self {
        match color {
            DeviceColor::Gray => Self::DeviceGray,
            DeviceColor::Rgb => Self::DeviceRGB,
            DeviceColor::Cmyk => Self::DeviceCMYK,
        }
    }
}

impl ColorSpace {
    /// Returns the color space `name` always identifies, regardless of resources.
    #[must_use]
    pub fn from_reserved_name(name: &[u8]) -> Option<Self> {
        if name == b"Pattern" {
            return Some(Self::Pattern(None));
        }
        DeviceColor::from_name(name).map(Self::from)
    }

    /// Returns the number of color components required as *input* to this color space.
    ///
    /// For `Indexed`, this is always 1 (the palette index), regardless of how many
    /// components the base space uses.
    #[must_use]
    pub fn num_color_components(&self) -> usize {
        match self {
            Self::DeviceGray | Self::CalGray(_) => 1,
            Self::DeviceRGB | Self::CalRGB(_) | Self::Lab(_) => 3,
            Self::DeviceCMYK => 4,
            // Indexed takes a single integer index as input.
            Self::Indexed(_) => 1,
            Self::ICCBased(icc) => icc.num_components,
            Self::Separation(_) => 1,
            Self::DeviceN(dn) => dn.num_components(),
            // Pattern color is set by the pattern resource, not by numeric components.
            Self::Pattern(_) => 0,
        }
    }

    /// Returns the number of bits per pixel given the bits per component.
    ///
    /// Calculated as `bits_per_component * num_color_components()`.
    /// Uses saturating multiplication to prevent overflow.
    #[must_use]
    pub fn bits_per_pixel(&self, bits_per_component: usize) -> usize {
        bits_per_component.saturating_mul(self.num_color_components())
    }

    /// Returns `true` if this is a device-dependent color space.
    #[must_use]
    pub const fn is_device_space(&self) -> bool {
        self.device_color().is_some()
    }

    /// Returns the device color space this is, if it is one.
    #[must_use]
    pub const fn device_color(&self) -> Option<DeviceColor> {
        match self {
            Self::DeviceGray => Some(DeviceColor::Gray),
            Self::DeviceRGB => Some(DeviceColor::Rgb),
            Self::DeviceCMYK => Some(DeviceColor::Cmyk),
            _ => None,
        }
    }

    /// Returns the space that colors in this one are given or approximated in: the base of
    /// a palette, the alternate of named colorants, or the space of uncolored patterns.
    ///
    /// The alternate of an ICCBased space is not one, since it only stands in for a profile
    /// that cannot be used.
    #[must_use]
    pub fn underlying(&self) -> Option<&Self> {
        match self {
            Self::Indexed(indexed) => Some(&indexed.base),
            Self::Separation(separation) => Some(&separation.alternate_space),
            Self::DeviceN(device_n) => Some(&device_n.alternate_space),
            Self::Pattern(underlying) => underlying.as_deref(),
            _ => None,
        }
    }

    /// Returns the device color space that colors in this one are given or approximated in: this
    /// space, or the one [underlying](Self::underlying) it.
    #[must_use]
    pub fn underlying_device_color(&self) -> Option<DeviceColor> {
        self.underlying().unwrap_or(self).device_color()
    }

    /// Returns the device space that draws this space's samples unchanged, if there is one.
    ///
    /// A device space is its own equivalent. An ICCBased space draws through its
    /// alternate until ICC colour management exists, so it has one when that alternate
    /// does.
    #[must_use]
    pub fn device_equivalent(&self) -> Option<Self> {
        match self {
            Self::ICCBased(icc) => icc.device_equivalent(),
            space if space.is_device_space() => Some(space.clone()),
            _ => None,
        }
    }

    /// Returns the device space that draws an image's samples in this space unchanged,
    /// if there is one.
    ///
    /// Calibrated gray and RGB image samples draw as their device counterparts: the
    /// calibration applies only to colors painted in the space. Every other space draws
    /// its image samples through its [`Self::device_equivalent`].
    #[must_use]
    pub fn image_device_equivalent(&self) -> Option<Self> {
        match self {
            Self::CalGray(_) => Some(Self::DeviceGray),
            Self::CalRGB(_) => Some(Self::DeviceRGB),
            space => space.device_equivalent(),
        }
    }

    pub fn apply(&self, components: &[f32]) -> Result<Color, ColorSpaceError> {
        match self {
            ColorSpace::Indexed(indexed) => indexed.apply(components),
            ColorSpace::Separation(separation) => separation.apply(components),
            ColorSpace::ICCBased(icc) => icc.apply(components),
            ColorSpace::Lab(lab) => lab.apply(components),
            ColorSpace::CalGray(cal_gray) => cal_gray.apply(components),
            ColorSpace::CalRGB(cal_rgb) => cal_rgb.apply(components),
            ColorSpace::DeviceN(dn) => dn.apply(components),
            device_space @ (ColorSpace::DeviceGray
            | ColorSpace::DeviceRGB
            | ColorSpace::DeviceCMYK) => {
                let expected_components = device_space.num_color_components();
                Color::from_device_components(components)
                    .filter(|_| components.len() == expected_components)
                    .ok_or(ColorSpaceError::ComponentCountMismatch {
                        expected: expected_components,
                        found: components.len(),
                    })
            }
            ColorSpace::Pattern(_) => Err(ColorSpaceError::Unsupported(
                "Pattern color space: color is set by the pattern resource, not by components"
                    .into(),
            )),
        }
    }

    /// Converts the operands of a color operator (`SC`, `SCN`, `sc`, `scn`) to a color.
    ///
    /// In a device space operands beyond the space's component count are ignored, so the
    /// space stays selected. Only when there are too few for it does their number select
    /// gray, RGB or CMYK. Every other space is as strict as [`Self::apply`].
    ///
    /// # Errors
    ///
    /// Returns an error if the operands do not form a color in this space.
    pub fn color_from_operands(&self, operands: &[f32]) -> Result<Color, ColorSpaceError> {
        if !self.is_device_space() {
            return self.apply(operands);
        }
        let own = operands
            .get(..self.num_color_components())
            .unwrap_or(operands);
        Color::from_device_components(own).ok_or_else(|| ColorSpaceError::ComponentCountMismatch {
            expected: self.num_color_components(),
            found: operands.len(),
        })
    }

    /// Returns the space that color components given along with a pattern name belong to.
    ///
    /// For a Pattern space with an underlying space, as uncolored tiling patterns use, it
    /// is the underlying space. Every other space is its own.
    #[must_use]
    pub fn pattern_component_space(&self) -> &Self {
        match self {
            Self::Pattern(Some(underlying)) => underlying,
            _ => self,
        }
    }
}

#[cfg(test)]
mod tests {
    use pdf_graphics::color::Color;

    use super::ColorSpace;
    use crate::error::ColorSpaceError;

    #[test]
    fn applies_device_color_space_components() {
        assert_eq!(
            ColorSpace::DeviceGray.apply(&[0.5]).expect("valid gray"),
            Color::from_gray(0.5)
        );
        assert_eq!(
            ColorSpace::DeviceRGB
                .apply(&[0.1, 0.2, 0.3])
                .expect("valid RGB"),
            Color::from_rgb(0.1, 0.2, 0.3)
        );
        assert_eq!(
            ColorSpace::DeviceCMYK
                .apply(&[0.1, 0.2, 0.3, 0.4])
                .expect("valid CMYK"),
            Color::from_cmyk(0.1, 0.2, 0.3, 0.4)
        );
    }

    #[test]
    fn device_color_space_remains_strict_about_component_count() {
        let error = ColorSpace::DeviceRGB
            .apply(&[0.5])
            .expect_err("DeviceRGB must not interpret one component as gray");

        assert!(matches!(
            error,
            ColorSpaceError::ComponentCountMismatch {
                expected: 3,
                found: 1
            }
        ));
    }
}
