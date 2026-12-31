//! The color spaces of devices.

/// A color space whose colors depend on the device.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeviceColor {
    /// `/DeviceGray`
    Gray,
    /// `/DeviceRGB`
    Rgb,
    /// `/DeviceCMYK`
    Cmyk,
}

impl DeviceColor {
    /// The device color space called `name`, if it is one.
    pub fn from_name(name: &[u8]) -> Option<Self> {
        match name {
            b"DeviceGray" => Some(Self::Gray),
            b"DeviceRGB" => Some(Self::Rgb),
            b"DeviceCMYK" => Some(Self::Cmyk),
            _ => None,
        }
    }

    /// The device color space with `count` components, if there is one.
    pub const fn from_component_count(count: u8) -> Option<Self> {
        match count {
            1 => Some(Self::Gray),
            3 => Some(Self::Rgb),
            4 => Some(Self::Cmyk),
            _ => None,
        }
    }

    /// The number of components of a color.
    pub const fn component_count(self) -> u8 {
        match self {
            Self::Gray => 1,
            Self::Rgb => 3,
            Self::Cmyk => 4,
        }
    }

    /// The name of the color space.
    pub const fn name(self) -> &'static [u8] {
        match self {
            Self::Gray => b"DeviceGray",
            Self::Rgb => b"DeviceRGB",
            Self::Cmyk => b"DeviceCMYK",
        }
    }
}
