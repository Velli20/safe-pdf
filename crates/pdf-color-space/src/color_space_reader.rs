use std::sync::Arc;

use pdf_object_reader::{
    FromPdfObject, ObjectAccess, ObjectContext, ReadResult, object_variant::ObjectVariant,
    pdf_name::PdfName,
};

use crate::{
    color_space::ColorSpace, color_space_family::ColorSpaceFamily, device_color::DeviceColor,
    error::ColorSpaceError,
};

/// Reads a color space given as a name (e.g., `/DeviceRGB`) or as an array
/// (e.g., `[/Indexed /DeviceRGB 255 <lookup data>]`).
///
/// Nested color spaces are read through the same traversal, so the reader's
/// decode-depth limit and cycle detection bound maliciously nested definitions.
impl FromPdfObject for ColorSpace {
    fn from_pdf_object(
        mut context: ObjectContext<'_, impl ObjectAccess + ?Sized>,
    ) -> ReadResult<Self> {
        let object = context.object();
        let ObjectVariant::Array(array) = object else {
            let name = context.decode::<PdfName>()?;
            return Ok(Self::from_name(name.as_bytes())?);
        };
        let Some(first) = array.first() else {
            return Err(ColorSpaceError::InvalidColorSpace {
                description: "empty color space array".into(),
            }
            .into());
        };
        // A one-element array names its family alone, as in `[/DeviceRGB]`.
        if array.len() == 1 {
            return context.read(first);
        }
        match context.read(first)? {
            ColorSpaceFamily::Device(color) => Err(ColorSpaceError::InvalidColorSpace {
                description: format!(
                    "unsupported color space type: /{} (array with {} elements)",
                    String::from_utf8_lossy(color.name()),
                    array.len()
                ),
            }
            .into()),
            ColorSpaceFamily::Indexed => context.decode().map(Arc::new).map(Self::Indexed),
            ColorSpaceFamily::Separation => context.decode().map(Arc::new).map(Self::Separation),
            ColorSpaceFamily::DeviceN => context.decode().map(Arc::new).map(Self::DeviceN),
            // The second element is the underlying color space used with uncolored
            // tiling patterns.
            ColorSpaceFamily::Pattern => Ok(Self::Pattern(Some(Arc::new(context.array()?.at(1)?)))),
            ColorSpaceFamily::IccBased => {
                let SoleParameter(profile) = context.decode()?;
                Ok(Self::ICCBased(Arc::new(profile)))
            }
            ColorSpaceFamily::Lab => {
                let SoleParameter(lab) = context.decode()?;
                Ok(Self::Lab(Arc::new(lab)))
            }
            ColorSpaceFamily::CalGray => {
                let SoleParameter(gray) = context.decode()?;
                Ok(Self::CalGray(Arc::new(gray)))
            }
            ColorSpaceFamily::CalRgb => {
                let SoleParameter(rgb) = context.decode()?;
                Ok(Self::CalRGB(Arc::new(rgb)))
            }
        }
    }
}

impl ColorSpace {
    /// The color space `name` stands for on its own.
    ///
    /// # Errors
    /// Fails when it is not the name of a color space without parameters.
    fn from_name(name: &[u8]) -> Result<Self, ColorSpaceError> {
        if let Some(space) = Self::from_reserved_name(name) {
            return Ok(space);
        }
        // Default color spaces substitute for the device spaces when a resource-level
        // override is not available. Without access to the resource dictionary here,
        // fall back to the corresponding device space.
        match name {
            b"DefaultGray" => Ok(DeviceColor::Gray.into()),
            b"DefaultRGB" => Ok(DeviceColor::Rgb.into()),
            b"DefaultCMYK" => Ok(DeviceColor::Cmyk.into()),
            unknown => Err(ColorSpaceError::InvalidColorSpace {
                description: format!(
                    "unsupported color space name: /{}",
                    String::from_utf8_lossy(unknown)
                ),
            }),
        }
    }
}

/// The parameter of a color space whose array holds nothing else, as in `[/Lab parameters]`.
struct SoleParameter<T>(T);

impl<T: FromPdfObject> FromPdfObject for SoleParameter<T> {
    fn from_pdf_object(context: ObjectContext<'_, impl ObjectAccess + ?Sized>) -> ReadResult<Self> {
        let mut array = context.array()?;
        let found = array.array().len();
        if found != 2 {
            let family = array.at::<PdfName>(0)?;
            return Err(ColorSpaceError::InvalidColorSpace {
                description: format!(
                    "/{} requires 2 elements, found {found}",
                    String::from_utf8_lossy(family.as_bytes())
                ),
            }
            .into());
        }
        array.at(1).map(Self)
    }
}

#[cfg(test)]
#[allow(clippy::panic)]
mod tests {
    use pdf_object_reader::{EmptySource, object_variant::ObjectVariant};

    use crate::{color_space::ColorSpace, error::ColorSpaceError};

    fn name(value: &str) -> ObjectVariant {
        pdf_object_reader::pdf_string::PdfString::from(
            value.as_bytes(),
            pdf_object_reader::string_kind::StringKind::Name,
        )
    }

    #[test]
    fn parses_single_name_device_color_space_arrays() {
        let cases = [
            (
                ObjectVariant::Array(vec![name("DeviceGray")].into()),
                ColorSpace::DeviceGray,
            ),
            (
                ObjectVariant::Array(vec![name("DeviceRGB")].into()),
                ColorSpace::DeviceRGB,
            ),
            (
                ObjectVariant::Array(vec![name("DeviceCMYK")].into()),
                ColorSpace::DeviceCMYK,
            ),
        ];

        for (object, expected) in cases {
            let parsed = pdf_object_reader::ObjectReader::new(EmptySource)
                .read::<ColorSpace>(&object)
                .unwrap();

            match (parsed, expected) {
                (ColorSpace::DeviceGray, ColorSpace::DeviceGray)
                | (ColorSpace::DeviceRGB, ColorSpace::DeviceRGB)
                | (ColorSpace::DeviceCMYK, ColorSpace::DeviceCMYK) => {}
                (parsed, expected) => {
                    panic!("expected {expected:?} for single-name array, got {parsed:?}");
                }
            }
        }
    }

    #[test]
    fn parses_single_name_pattern_array() {
        let parsed = pdf_object_reader::ObjectReader::new(EmptySource)
            .read::<ColorSpace>(&ObjectVariant::Array(vec![name("Pattern")].into()))
            .unwrap();

        assert!(matches!(parsed, ColorSpace::Pattern(None)));
    }

    #[test]
    fn rejects_empty_color_space_array() {
        let error = pdf_object_reader::ObjectReader::new(EmptySource)
            .read::<ColorSpace>(&ObjectVariant::Array(
                pdf_object_reader::pdf_array::PdfArray::new(Vec::new()),
            ))
            .unwrap_err();

        assert!(matches!(
            error,
            pdf_object_reader::ObjectReadError::Decode { source, .. } if matches!(source.downcast_ref::<ColorSpaceError>(), Some(ColorSpaceError::InvalidColorSpace { description }) if description == "empty color space array")
        ));
    }

    #[test]
    fn rejects_unsupported_multi_element_color_space_array() {
        let error = pdf_object_reader::ObjectReader::new(EmptySource)
            .read::<ColorSpace>(&ObjectVariant::Array(
                vec![name("DeviceGray"), ObjectVariant::Integer(1)].into(),
            ))
            .unwrap_err();

        assert!(matches!(
            error,
            pdf_object_reader::ObjectReadError::Decode { source, .. } if matches!(source.downcast_ref::<ColorSpaceError>(), Some(ColorSpaceError::InvalidColorSpace { description }) if description == "unsupported color space type: /DeviceGray (array with 2 elements)")
        ));
    }
}
