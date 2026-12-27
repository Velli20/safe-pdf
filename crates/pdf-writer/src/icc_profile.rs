//! ICC profiles and what their headers declare.

use bytes::Bytes;
use pdf_object_reader::{
    dictionary::Dictionary, object_id::ObjectId, object_variant::ObjectVariant,
    stream::StreamObject,
};

use crate::{
    error::WriteError,
    object_store::ObjectStore,
    object_write_error::ObjectWriteResult,
    resource_builder::{Resource, ResourceCategory},
    to_pdf_object::ToPdfObject,
};

/// The first major version of ICC profiles that PDF does not know.
const UNSUPPORTED_VERSION: u8 = 5;

/// An embedded ICC profile, used as a color space or an output intent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IccProfile {
    /// The profile file.
    pub data: Bytes,
}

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

impl IccColorSpace {
    /// The least and greatest value of each component of a color.
    const fn component_ranges(self) -> &'static [[i64; 2]] {
        match self {
            Self::Gray => &[[0, 1]],
            Self::Rgb => &[[0, 1]; 3],
            Self::Cmyk => &[[0, 1]; 4],
            Self::Lab => &[[0, 100], [-128, 127], [-128, 127]],
        }
    }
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

    /// Reads the header of the profile in the stream `profile` of `objects`; `None` when there
    /// is no such stream, or as [`Self::read`] does.
    pub(crate) fn read_object(objects: &ObjectStore, profile: ObjectId) -> Option<Self> {
        match objects.get(profile.number)? {
            ObjectVariant::Stream(stream) => Self::read(stream.raw_data()),
            _ => None,
        }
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

impl Resource for IccProfile {
    const CATEGORY: ResourceCategory = ResourceCategory::ColorSpace;
}

impl ToPdfObject for IccProfile {
    fn to_pdf_object(&self, objects: &mut ObjectStore) -> ObjectWriteResult<ObjectVariant> {
        let ranges = IccHeader::read(&self.data)
            .ok_or(WriteError::MalformedProfile)?
            .color_space
            .component_ranges();
        let components = ObjectVariant::Integer(i64::try_from(ranges.len())?);
        let mut dictionary = Dictionary::from_entries([(b"N", components)]);
        // Components range from 0 to 1 unless stated otherwise.
        if ranges.iter().any(|range| *range != [0, 1]) {
            dictionary.insert(b"Range", ranges.as_flattened().to_pdf_object(objects)?);
        }
        let profile = objects.add(&StreamObject::new(0, 0, dictionary, self.data.clone()))?;
        Ok(ObjectVariant::Array(
            vec![
                ObjectVariant::name_from_bytes(b"ICCBased"),
                ObjectVariant::Reference(profile.id()),
            ]
            .into(),
        ))
    }
}
