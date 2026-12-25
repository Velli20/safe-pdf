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
    /// The modes PDF defines.
    const PDF_MODES: [Self; 16] = [
        Self::Normal,
        Self::Multiply,
        Self::Screen,
        Self::Overlay,
        Self::Darken,
        Self::Lighten,
        Self::ColorDodge,
        Self::ColorBurn,
        Self::HardLight,
        Self::SoftLight,
        Self::Difference,
        Self::Exclusion,
        Self::Hue,
        Self::Saturation,
        Self::Color,
        Self::Luminosity,
    ];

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
        Self::PDF_MODES
            .into_iter()
            .find(|mode| mode.pdf_name().map(str::as_bytes) == Some(value))
            .unwrap_or(Self::Unknown)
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
