//! Checks of colors and the output conditions they are meant for.

use pdf_object_reader::{
    ObjectReader, dictionary::Dictionary, object_id::ObjectId, object_variant::ObjectVariant,
    pdf_array::PdfArray,
};

use crate::{
    conformance::{Conformance, ConformanceReport, ConformanceViolation},
    icc_header::{IccColorSpace, IccHeader},
    object_store::ObjectStore,
};

/// A color space whose colors depend on the device.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum DeviceColor {
    /// `/DeviceGray`
    Gray,
    /// `/DeviceRGB`
    Rgb,
    /// `/DeviceCMYK`
    Cmyk,
}

impl DeviceColor {
    /// The device color space called `name`, if it is one.
    pub(crate) fn from_name(name: &[u8]) -> Option<Self> {
        match name {
            b"DeviceGray" => Some(Self::Gray),
            b"DeviceRGB" => Some(Self::Rgb),
            b"DeviceCMYK" => Some(Self::Cmyk),
            _ => None,
        }
    }
}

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
        let intents: Option<Vec<Dictionary>> =
            reader.optional(catalog, b"OutputIntents").ok().flatten();
        let mut output = Self::default();
        for intent in intents.unwrap_or_default() {
            let Some(ObjectVariant::Reference(profile)) = intent.get(b"DestOutputProfile") else {
                continue;
            };
            if output.profiles.contains(profile) {
                continue;
            }
            if output.profiles.is_empty()
                && let Some(ObjectVariant::Stream(stream)) = reader.source().get(profile.number)
            {
                output.color_space = IccHeader::read(stream.raw_data()).map(|it| it.color_space);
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
            None,
        );
    }

    /// Checks that the output intent gives colors of `color`, used by `object`, a meaning.
    pub(crate) fn check_device_color(
        &self,
        color: DeviceColor,
        object: ObjectId,
        report: &mut ConformanceReport,
    ) {
        let Some(color_space) = self.color_space else {
            report.add(ConformanceViolation::MissingOutputIntent, Some(object));
            return;
        };
        let is_suitable = match color {
            DeviceColor::Gray => true,
            DeviceColor::Rgb => color_space == IccColorSpace::Rgb,
            DeviceColor::Cmyk => color_space == IccColorSpace::Cmyk,
        };
        report.require(
            is_suitable,
            ConformanceViolation::UnsuitableOutputIntent,
            Some(object),
        );
    }

    /// Checks that there is a color space for `object` to be blended in.
    pub(crate) fn check_transparency(&self, object: ObjectId, report: &mut ConformanceReport) {
        report.require(
            self.color_space.is_some(),
            ConformanceViolation::MissingOutputIntent,
            Some(object),
        );
    }

    /// Checks the color space `space`, an array in `object`.
    pub(crate) fn check_color_space(
        &self,
        space: &PdfArray,
        object: ObjectId,
        reader: &ObjectReader<&ObjectStore>,
        report: &mut ConformanceReport,
    ) {
        let Some(ObjectVariant::String(family)) = space.first() else {
            return;
        };
        match family.as_bytes() {
            b"Separation" => {
                if let Some(ObjectVariant::String(alternate)) = space.get(2)
                    && let Some(color) = DeviceColor::from_name(alternate.as_bytes())
                {
                    self.check_device_color(color, object, report);
                }
            }
            b"ICCBased" => {
                let Some(ObjectVariant::Reference(profile)) = space.get(1) else {
                    return;
                };
                let header = match reader.source().get(profile.number) {
                    Some(ObjectVariant::Stream(stream)) => IccHeader::read(stream.raw_data()),
                    _ => None,
                };
                report.require(
                    header.is_some_and(|header| header.is_input()),
                    ConformanceViolation::UnsuitableProfile,
                    Some(object),
                );
            }
            _ => {}
        }
    }

    /// Checks the color spaces that content names, which are listed in `named`.
    pub(crate) fn check_named(
        &self,
        named: &Dictionary,
        object: ObjectId,
        reader: &ObjectReader<&ObjectStore>,
        report: &mut ConformanceReport,
    ) {
        let is_cmyk = self.color_space == Some(IccColorSpace::Cmyk);
        if report.conformance != Conformance::PdfA4 || !is_cmyk {
            return;
        }
        for (_, space) in named.iter() {
            let space: PdfArray = reader.read(space).unwrap_or_default();
            if let Some(ObjectVariant::Reference(profile)) = space.get(1) {
                report.require(
                    !self.profiles.contains(profile),
                    ConformanceViolation::UnsuitableProfile,
                    Some(object),
                );
            }
        }
    }
}
