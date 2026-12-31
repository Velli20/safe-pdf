//! The families of color spaces that arrays define.

use pdf_object_reader::{
    FromPdfObject, ObjectAccess, ObjectContext, ReadResult, pdf_name::PdfName,
};

use crate::{device_color::DeviceColor, error::ColorSpaceError};

/// The kind of color space an array defines, which its first element names.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ColorSpaceFamily {
    /// A device color space, which has no parameters.
    Device(DeviceColor),
    /// `/Indexed`
    Indexed,
    /// `/Separation`
    Separation,
    /// `/DeviceN`
    DeviceN,
    /// `/Pattern`
    Pattern,
    /// `/ICCBased`
    IccBased,
    /// `/Lab`
    Lab,
    /// `/CalGray`
    CalGray,
    /// `/CalRGB`
    CalRgb,
}

impl FromPdfObject for ColorSpaceFamily {
    fn from_pdf_object(context: ObjectContext<'_, impl ObjectAccess + ?Sized>) -> ReadResult<Self> {
        let name = context.decode::<PdfName>()?;
        if let Some(color) = DeviceColor::from_name(name.as_bytes()) {
            return Ok(Self::Device(color));
        }
        Ok(match name.as_bytes() {
            b"Indexed" => Self::Indexed,
            b"Separation" => Self::Separation,
            b"DeviceN" => Self::DeviceN,
            b"Pattern" => Self::Pattern,
            b"ICCBased" => Self::IccBased,
            b"Lab" => Self::Lab,
            b"CalGray" => Self::CalGray,
            b"CalRGB" => Self::CalRgb,
            unknown => {
                return Err(ColorSpaceError::InvalidColorSpace {
                    description: format!(
                        "unsupported color space type: /{}",
                        String::from_utf8_lossy(unknown)
                    ),
                }
                .into());
            }
        })
    }
}
