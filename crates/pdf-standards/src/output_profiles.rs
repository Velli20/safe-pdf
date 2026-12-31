//! Checks of colors and the output conditions they are meant for.

use pdf_color_space::{
    color_space::ColorSpace,
    color_space_family::ColorSpaceFamily,
    device_color::DeviceColor,
    icc_profile::{IccColorSpace, IccHeader},
};
use pdf_object_reader::{
    ObjectReader, dictionary::Dictionary, object_id::ObjectId, object_variant::ObjectVariant,
    pdf_array::PdfArray,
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
        let color = space.underlying().unwrap_or(&space).device_color();
        if let Some(color) = color {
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

    /// Checks the color spaces that content names, which are listed in `named`.
    pub(crate) fn check_named(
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
