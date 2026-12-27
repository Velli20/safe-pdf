//! Checks of colors and the output conditions they are meant for.

use pdf_color_space::{
    device_color::DeviceColor,
    icc_profile::{IccColorSpace, IccHeader},
};
use pdf_object_reader::{
    ObjectReader, dictionary::Dictionary, object_id::ObjectId, object_variant::ObjectVariant,
    pdf_array::PdfArray,
};
use pdf_object_writer::ObjectStore;

use crate::conformance::{Conformance, ConformanceReport, ConformanceViolation, ObjectReport};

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
            let Some(ObjectVariant::Reference(profile)) = intent.get(b"DestOutputProfile") else {
                continue;
            };
            if output.profiles.contains(profile) {
                continue;
            }
            if output.profiles.is_empty() {
                output.color_space = IccHeader::read_object(reader.source(), *profile)
                    .map(|header| header.color_space);
            }
            output.profiles.push(*profile);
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

    /// Checks the color space `space`.
    pub(crate) fn check_color_space(
        &self,
        space: &PdfArray,
        reader: &ObjectReader<&ObjectStore>,
        report: &mut ObjectReport<'_>,
    ) {
        let Some(ObjectVariant::String(family)) = space.first() else {
            return;
        };
        match family.as_bytes() {
            b"Separation" => {
                if let Some(ObjectVariant::String(alternate)) = space.get(2)
                    && let Some(color) = DeviceColor::from_name(alternate.as_bytes())
                {
                    self.check_device_color(color, report);
                }
            }
            b"ICCBased" => {
                let Some(ObjectVariant::Reference(profile)) = space.get(1) else {
                    return;
                };
                report.require(
                    IccHeader::read_object(reader.source(), *profile)
                        .is_some_and(|header| header.is_input()),
                    ConformanceViolation::UnsuitableProfile,
                );
            }
            _ => {}
        }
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
