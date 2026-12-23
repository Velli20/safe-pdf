//! Colors and the color spaces they are given in.

use bytes::Bytes;
use pdf_object_reader::object_variant::ObjectVariant;

use crate::{
    encode::ToPdfObject,
    error::WriteResult,
    object_ref::ObjectRef,
    object_store::ObjectStore,
    pattern::TilingPattern,
    resource_builder::{Resource, ResourceCategory},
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

impl Resource for IccProfile {
    const CATEGORY: ResourceCategory = ResourceCategory::ColorSpace;
}

impl Resource for SpotColor {
    const CATEGORY: ResourceCategory = ResourceCategory::ColorSpace;
}

impl ToPdfObject for IccProfile {
    fn to_pdf_object(&self, objects: &mut ObjectStore) -> WriteResult<ObjectVariant> {
        todo!("write [/ICCBased stream] with /N from the profile header")
    }
}

impl ToPdfObject for SpotColor {
    fn to_pdf_object(&self, objects: &mut ObjectStore) -> WriteResult<ObjectVariant> {
        todo!("write a /Separation color space with an exponential tint transform")
    }
}
