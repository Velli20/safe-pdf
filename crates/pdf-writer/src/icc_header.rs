//! What the header of an ICC profile declares.

/// The first major version of ICC profiles that PDF does not know.
const UNSUPPORTED_VERSION: u8 = 5;

/// The kind of color an ICC profile describes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum IccColorSpace {
    /// Gray.
    Gray,
    /// RGB.
    Rgb,
    /// CMYK.
    Cmyk,
    /// CIE L*a*b*.
    Lab,
}

/// The kind of device an ICC profile describes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum IccDeviceClass {
    /// A printer.
    Output,
    /// A monitor.
    Display,
    /// A scanner or camera.
    Input,
    /// None: the profile converts between color spaces.
    ColorSpace,
}

/// The header of an ICC profile that PDF can use.
#[derive(Debug, Clone, Copy)]
pub(crate) struct IccHeader {
    /// The kind of color.
    pub(crate) color_space: IccColorSpace,
    /// The kind of device, unless it is one PDF cannot use profiles of.
    class: Option<IccDeviceClass>,
    /// The major version of the format.
    version: u8,
}

impl IccHeader {
    /// Reads the header of `profile`; `None` when it has none, or is for another kind of
    /// color.
    pub(crate) fn read(profile: &[u8]) -> Option<Self> {
        let color_space = match profile.get(16..20)? {
            b"GRAY" => IccColorSpace::Gray,
            b"RGB " => IccColorSpace::Rgb,
            b"CMYK" => IccColorSpace::Cmyk,
            b"Lab " => IccColorSpace::Lab,
            _ => return None,
        };
        let class = match profile.get(12..16)? {
            b"prtr" => Some(IccDeviceClass::Output),
            b"mntr" => Some(IccDeviceClass::Display),
            b"scnr" => Some(IccDeviceClass::Input),
            b"spac" => Some(IccDeviceClass::ColorSpace),
            _ => None,
        };
        Some(Self {
            color_space,
            class,
            version: *profile.get(8)?,
        })
    }

    /// Whether colors can be given in the profile's color space in archived documents.
    pub(crate) fn is_input(self) -> bool {
        self.class.is_some() && self.version < UNSUPPORTED_VERSION
    }

    /// Whether the profile can be that of an output intent.
    pub(crate) fn is_output(self) -> bool {
        matches!(
            self.class,
            Some(IccDeviceClass::Output | IccDeviceClass::Display)
        ) && self.color_space != IccColorSpace::Lab
            && self.version < UNSUPPORTED_VERSION
    }
}
