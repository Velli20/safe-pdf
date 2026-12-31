//! Checks of colors and the output conditions they are meant for.

use pdf_color_space::{
    color_space::ColorSpace,
    color_space_family::ColorSpaceFamily,
    device_color::DeviceColor,
    icc_profile::{IccColorSpace, IccHeader},
};
use pdf_object_reader::{
    FromPdfObject, ObjectAccess, ObjectContext, ObjectReader, ReadResult, dictionary::Dictionary,
    object_id::ObjectId, object_variant::ObjectVariant, pdf_array::PdfArray, pdf_name::PdfName,
};
use pdf_object_writer::ObjectStore;

use crate::{
    conformance::{Conformance, ConformanceViolation},
    report::{ConformanceReport, ObjectReport},
};

/// The profiles of a document's output intents.
#[derive(Default)]
pub(crate) struct OutputProfiles {
    /// The objects of the profiles.
    profiles: Vec<ObjectId>,
    /// The colors the first of them is for.
    color_space: Option<IccColorSpace>,
}

impl OutputProfiles {
    /// Reads the output intents of `catalog`.
    pub(crate) fn read(catalog: &Dictionary, reader: &ObjectReader<&ObjectStore>) -> Self {
        let intents: Option<Vec<Dictionary>> = reader.lenient(catalog, b"OutputIntents");
        let mut output = Self::default();
        for intent in intents.unwrap_or_default() {
            let Some(profile) = intent.reference(b"DestOutputProfile") else {
                continue;
            };
            if output.profiles.contains(&profile) {
                continue;
            }
            if output.profiles.is_empty() {
                output.color_space = IccHeader::read_object(reader.source(), profile)
                    .map(|header| header.color_space);
            }
            output.profiles.push(profile);
        }
        output
    }

    /// Checks that all output intents have the same profile.
    pub(crate) fn check(&self, report: &mut ConformanceReport) {
        report.require(
            self.profiles.len() <= 1,
            ConformanceViolation::UnsuitableOutputIntent,
        );
    }

    /// Checks that the output intent gives colors of `color` a meaning.
    pub(crate) fn check_device_color(&self, color: DeviceColor, report: &mut ObjectReport<'_>) {
        let Some(color_space) = self.color_space else {
            report.add(ConformanceViolation::MissingOutputIntent);
            return;
        };
        let is_suitable = match color {
            DeviceColor::Gray => true,
            DeviceColor::Rgb => color_space == IccColorSpace::Rgb,
            DeviceColor::Cmyk => color_space == IccColorSpace::Cmyk,
        };
        report.require(is_suitable, ConformanceViolation::UnsuitableOutputIntent);
    }

    /// Checks that there is a color space for transparency to be blended in.
    pub(crate) fn check_transparency(&self, report: &mut ObjectReport<'_>) {
        report.require(
            self.color_space.is_some(),
            ConformanceViolation::MissingOutputIntent,
        );
    }

    /// Checks the color space, or the named color spaces, in the entry `key` of `dictionary`.
    pub(crate) fn check_entry(
        &self,
        dictionary: &Dictionary,
        key: &[u8],
        reader: &ObjectReader<&ObjectStore>,
        report: &mut ObjectReport<'_>,
    ) {
        match reader.lenient(dictionary, key) {
            Some(ColorSpaceEntry::Device(color)) => self.check_device_color(color, report),
            Some(ColorSpaceEntry::Named(named)) => {
                for (name, _) in named.iter() {
                    let space = reader.lenient(&named, name);
                    if let Some(ColorSpaceEntry::Device(color)) = space {
                        self.check_device_color(color, report);
                    }
                }
                self.check_named_profiles(&named, reader, report);
            }
            Some(ColorSpaceEntry::Other) | None => {}
        }
    }

    /// Checks `value` if it is an array that defines a color space.
    ///
    /// A color space within it is only checked if it is a device color space. Arrays are
    /// checked on their own.
    pub(crate) fn check_color_space(
        &self,
        value: &ObjectVariant,
        reader: &ObjectReader<&ObjectStore>,
        report: &mut ObjectReport<'_>,
    ) {
        if !Self::is_color_space(value, reader) {
            return;
        }
        let Ok(space) = reader.read::<ColorSpace>(value) else {
            report.add(ConformanceViolation::MalformedColorSpace);
            return;
        };
        if let ColorSpace::ICCBased(icc) = &space {
            report.require(
                icc.header().is_some_and(|header| header.is_input()),
                ConformanceViolation::UnsuitableProfile,
            );
        }
        if let Some(color) = space.underlying_device_color() {
            self.check_device_color(color, report);
        }
    }

    /// Whether `value` is an array that starts with the name of a color space family.
    fn is_color_space(value: &ObjectVariant, reader: &ObjectReader<&ObjectStore>) -> bool {
        let ObjectVariant::Array(array) = value else {
            return false;
        };
        // Most arrays start with a number or reference, which need not be read.
        let Some(name @ ObjectVariant::String(_)) = array.first() else {
            return false;
        };
        reader.read::<ColorSpaceFamily>(name).is_ok()
    }

    /// Checks that the color spaces listed in `named` do not repeat the profile of a CMYK output
    /// intent, which PDF/A-4 forbids.
    fn check_named_profiles(
        &self,
        named: &Dictionary,
        reader: &ObjectReader<&ObjectStore>,
        report: &mut ObjectReport<'_>,
    ) {
        let is_cmyk = self.color_space == Some(IccColorSpace::Cmyk);
        if report.conformance() != Conformance::PdfA4 || !is_cmyk {
            return;
        }
        for (_, space) in named.iter() {
            let space: PdfArray = reader.read(space).unwrap_or_default();
            if let Some(ObjectVariant::Reference(profile)) = space.get(1) {
                report.require(
                    !self.profiles.contains(profile),
                    ConformanceViolation::UnsuitableProfile,
                );
            }
        }
    }
}

/// What an entry for color spaces holds.
enum ColorSpaceEntry {
    /// The name of a device color space.
    Device(DeviceColor),
    /// The color spaces that content names.
    Named(Dictionary),
    /// Something else, such as an array. Arrays are checked on their own.
    Other,
}

impl FromPdfObject for ColorSpaceEntry {
    fn from_pdf_object(context: ObjectContext<'_, impl ObjectAccess + ?Sized>) -> ReadResult<Self> {
        Ok(match context.object() {
            ObjectVariant::Dictionary(_) => Self::Named(context.decode()?),
            ObjectVariant::String(_) => {
                let name = context.decode::<PdfName>()?;
                DeviceColor::from_name(name.as_bytes()).map_or(Self::Other, Self::Device)
            }
            _ => Self::Other,
        })
    }
}
