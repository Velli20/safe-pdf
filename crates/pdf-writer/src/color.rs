//! Colors and the color spaces they are given in.

use std::slice;

use bytes::Bytes;
use pdf_content_stream_operators::color_operators::{ColorComponents, ColorOperands};
use pdf_graphics::color::Color;
use pdf_object_reader::{
    dictionary::Dictionary, object_variant::ObjectVariant, pdf_name::PdfName, stream::StreamObject,
};

use crate::{
    error::{WriteError, WriteResult},
    icc_header::{IccColorSpace, IccHeader},
    linear_function::LinearFunction,
    object_ref::ObjectRef,
    object_store::ObjectStore,
    pattern::TilingPattern,
    resource_builder::{Resource, ResourceBuilder, ResourceCategory},
    to_pdf_object::ToPdfObject,
};

/// A color to fill or stroke with. Opacity is part of the graphics state instead.
#[derive(Debug, Clone, PartialEq)]
pub enum ColorSpec {
    /// Device gray, from 0 (black) to 1 (white).
    Gray(f32),
    /// Device RGB, each component from 0 to 1.
    Rgb([f32; 3]),
    /// Device CMYK, each component from 0 to 1.
    Cmyk([f32; 4]),
    /// A color defined by an ICC profile.
    Icc {
        /// The profile.
        profile: ObjectRef<IccProfile>,
        /// One value per profile component.
        components: Vec<f32>,
    },
    /// A tint of a named ink.
    Spot {
        /// The ink.
        ink: ObjectRef<SpotColor>,
        /// The amount of ink, from 0 to 1.
        tint: f32,
    },
    /// A repeating pattern.
    Tiling(ObjectRef<TilingPattern>),
}

/// The color without its opacity.
impl From<Color> for ColorSpec {
    fn from(color: Color) -> Self {
        Self::Rgb([color.r, color.g, color.b])
    }
}

/// What a color is used for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ColorUse {
    /// Filling interiors.
    Fill,
    /// Stroking outlines.
    Stroke,
}

/// A color as the operands of the operators that select it.
pub(crate) struct SelectedColor {
    /// The name of its color space.
    pub(crate) space: PdfName,
    /// Its components or pattern.
    pub(crate) operands: ColorOperands,
}

impl ColorSpec {
    /// Names what the color uses in `resources` and returns the operands that select it.
    pub(crate) fn select(&self, resources: &mut ResourceBuilder) -> SelectedColor {
        let space = match self {
            Self::Gray(_) => PdfName::from(b"DeviceGray"),
            Self::Rgb(_) => PdfName::from(b"DeviceRGB"),
            Self::Cmyk(_) => PdfName::from(b"DeviceCMYK"),
            Self::Icc { profile, .. } => resources.name(*profile),
            Self::Spot { ink, .. } => resources.name(*ink),
            Self::Tiling(_) => PdfName::from(b"Pattern"),
        };
        let pattern = match self {
            Self::Tiling(pattern) => Some(resources.name(*pattern)),
            _ => None,
        };
        SelectedColor {
            space,
            operands: ColorOperands {
                components: ColorComponents::from(self.components()),
                pattern,
            },
        }
    }

    /// The color's values in its color space; none for a pattern.
    pub(crate) fn components(&self) -> &[f32] {
        match self {
            Self::Gray(gray) => slice::from_ref(gray),
            Self::Rgb(components) => components,
            Self::Cmyk(components) => components,
            Self::Icc { components, .. } => components,
            Self::Spot { tint, .. } => slice::from_ref(tint),
            Self::Tiling(_) => &[],
        }
    }

    /// The color space as an object, or `None` for a pattern.
    pub(crate) fn space(&self) -> Option<ObjectVariant> {
        match self {
            Self::Gray(_) => Some(ObjectVariant::name_from_bytes(b"DeviceGray")),
            Self::Rgb(_) => Some(ObjectVariant::name_from_bytes(b"DeviceRGB")),
            Self::Cmyk(_) => Some(ObjectVariant::name_from_bytes(b"DeviceCMYK")),
            Self::Icc { profile, .. } => Some(ObjectVariant::Reference(profile.id())),
            Self::Spot { ink, .. } => Some(ObjectVariant::Reference(ink.id())),
            Self::Tiling(_) => None,
        }
    }
}

/// An embedded ICC profile, used as a color space or an output intent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IccProfile {
    /// The profile file.
    pub data: Bytes,
}

/// A named printing ink with the color shown where the ink is unavailable.
#[derive(Debug, Clone, PartialEq)]
pub struct SpotColor {
    /// The ink's name, such as a Pantone reference.
    pub name: String,
    /// The CMYK equivalent of the full tint.
    pub fallback: [f32; 4],
}

impl IccProfile {
    /// The least and greatest value of each component of the profile's colors, from the color
    /// space signature in its header.
    fn component_ranges(&self) -> WriteResult<&'static [[i64; 2]]> {
        let header = IccHeader::read(&self.data).ok_or(WriteError::MalformedProfile)?;
        Ok(match header.color_space {
            IccColorSpace::Gray => &[[0, 1]],
            IccColorSpace::Rgb => &[[0, 1]; 3],
            IccColorSpace::Cmyk => &[[0, 1]; 4],
            IccColorSpace::Lab => &[[0, 100], [-128, 127], [-128, 127]],
        })
    }
}

impl Resource for IccProfile {
    const CATEGORY: ResourceCategory = ResourceCategory::ColorSpace;
}

impl Resource for SpotColor {
    const CATEGORY: ResourceCategory = ResourceCategory::ColorSpace;
}

impl ToPdfObject for IccProfile {
    fn to_pdf_object(&self, objects: &mut ObjectStore) -> WriteResult<ObjectVariant> {
        let ranges = self.component_ranges()?;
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

impl ToPdfObject for SpotColor {
    fn to_pdf_object(&self, objects: &mut ObjectStore) -> WriteResult<ObjectVariant> {
        let tint_transform = LinearFunction {
            start: &[0.0; 4],
            end: &self.fallback,
        };
        Ok(ObjectVariant::Array(
            vec![
                ObjectVariant::name_from_bytes(b"Separation"),
                ObjectVariant::name_from_bytes(self.name.as_bytes()),
                ObjectVariant::name_from_bytes(b"DeviceCMYK"),
                tint_transform.to_pdf_object(objects)?,
            ]
            .into(),
        ))
    }
}
