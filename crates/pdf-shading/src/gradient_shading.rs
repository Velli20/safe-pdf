//! Entries shared by Type 2 axial and Type 3 radial shadings.

use pdf_function::function::Function;
use pdf_graphics::interval::Interval;
use pdf_object_reader::{FromPdfObject, ObjectAccess, ObjectContext, ReadResult};

use crate::{color_stops::ColorStops, shading_attributes::ShadingAttributes};

/// Whether an axial or radial shading continues past each of its ends.
///
/// Neither end extends by default.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Extend {
    /// Whether the color at the start continues before it.
    pub start: bool,
    /// Whether the color at the end continues past it.
    pub end: bool,
}

impl Extend {
    /// Both ends extend.
    pub const BOTH: Self = Self {
        start: true,
        end: true,
    };
}

/// Reads an `/Extend` array of two booleans.
impl FromPdfObject for Extend {
    fn from_pdf_object(context: ObjectContext<'_, impl ObjectAccess + ?Sized>) -> ReadResult<Self> {
        let [start, end] = context.decode()?;
        Ok(Self { start, end })
    }
}

/// The color ramp of an axial or radial shading, apart from its `/Coords` geometry.
#[derive(Debug, Clone)]
pub struct GradientShading {
    /// The entries every shading type has in common.
    pub attributes: ShadingAttributes,
    /// Sampled color stops, which paint nothing past an end that does not extend.
    pub color_stops: ColorStops,
    /// Whether the shading extends beyond its start and end.
    pub extend: Extend,
}

/// Reads the shared entries and the `/Domain`, `/Function` and `/Extend` entries of an
/// axial or radial shading dictionary.
impl FromPdfObject for GradientShading {
    fn from_pdf_object(
        mut context: ObjectContext<'_, impl ObjectAccess + ?Sized>,
    ) -> ReadResult<Self> {
        let attributes = context.reborrow().decode::<ShadingAttributes>()?;
        let mut context = context.dictionary()?;
        let domain = context
            .optional::<Interval>(b"Domain")?
            .unwrap_or(Interval::UNIT);
        let function = context.required::<Function>(b"Function")?;
        let extend = context.optional::<Extend>(b"Extend")?.unwrap_or_default();
        Ok(Self {
            color_stops: ColorStops::from_function(
                &function,
                &attributes.color_space,
                domain,
                extend,
            )?,
            extend,
            attributes,
        })
    }
}
