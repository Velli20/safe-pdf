/// Represents the blend mode used for compositing graphics.
///
/// Blend modes determine how colors from different layers are combined.
#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum BlendMode {
    Normal,
    Multiply,
    Screen,
    Overlay,
    Darken,
    Lighten,
    ColorDodge,
    ColorBurn,
    HardLight,
    SoftLight,
    Difference,
    Exclusion,
    Hue,
    Saturation,
    Color,
    Luminosity,
    DestinationIn,
    /// A name this renderer does not implement; it composites as `Normal`.
    Unknown,
}

impl BlendMode {
    /// The mode's PDF name, or `None` for a mode PDF does not define.
    #[must_use]
    pub const fn pdf_name(self) -> Option<&'static str> {
        Some(match self {
            Self::Normal => "Normal",
            Self::Multiply => "Multiply",
            Self::Screen => "Screen",
            Self::Overlay => "Overlay",
            Self::Darken => "Darken",
            Self::Lighten => "Lighten",
            Self::ColorDodge => "ColorDodge",
            Self::ColorBurn => "ColorBurn",
            Self::HardLight => "HardLight",
            Self::SoftLight => "SoftLight",
            Self::Difference => "Difference",
            Self::Exclusion => "Exclusion",
            Self::Hue => "Hue",
            Self::Saturation => "Saturation",
            Self::Color => "Color",
            Self::Luminosity => "Luminosity",
            Self::DestinationIn | Self::Unknown => return None,
        })
    }
}

impl From<&[u8]> for BlendMode {
    fn from(value: &[u8]) -> Self {
        match value {
            b"Normal" => Self::Normal,
            b"Multiply" => Self::Multiply,
            b"Screen" => Self::Screen,
            b"Overlay" => Self::Overlay,
            b"Darken" => Self::Darken,
            b"Lighten" => Self::Lighten,
            b"ColorDodge" => Self::ColorDodge,
            b"ColorBurn" => Self::ColorBurn,
            b"HardLight" => Self::HardLight,
            b"SoftLight" => Self::SoftLight,
            b"Difference" => Self::Difference,
            b"Exclusion" => Self::Exclusion,
            b"Hue" => Self::Hue,
            b"Saturation" => Self::Saturation,
            b"Color" => Self::Color,
            b"Luminosity" => Self::Luminosity,
            _ => Self::Unknown,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::BlendMode;

    #[test]
    fn unrecognized_name_is_unknown_blend_mode() {
        assert_eq!(
            BlendMode::from(b"VendorBlend".as_slice()),
            BlendMode::Unknown
        );
    }
}
