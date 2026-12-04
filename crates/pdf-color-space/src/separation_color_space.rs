use std::sync::Arc;

use pdf_function::function::Function;
use pdf_graphics::color::Color;
use pdf_object_reader::{FromPdfObject, ObjectAccess, ObjectContext, ReadResult};

use crate::{color_space::ColorSpace, error::ColorSpaceError};

/// Separation color space.
///
/// Represents a single colorant that is not one of the standard device colorants.
/// Includes a fallback `alternate_space` and a `tint_transform` function to convert tint values.
#[derive(Debug, Clone)]
pub struct SeparationColorSpace {
    /// The colorant the space paints.
    pub colorant: SeparationColorant,
    /// The alternate color space to use if the separation is not supported.
    pub alternate_space: ColorSpace,
    /// The tint transform function (transforms tint 0.0-1.0 to alternate space).
    /// Typically a Function object (Dictionary or Stream).
    pub tint_transform: Function,
}

/// The colorant a Separation color space names.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SeparationColorant {
    /// `/None`: no colorant, so painting produces no marks.
    None,
    /// `/All`: every colorant of the output device.
    All,
    /// A specific named colorant.
    Named(Arc<[u8]>),
}

/// Reads a Separation colorant name.
impl FromPdfObject for SeparationColorant {
    fn from_pdf_object(context: ObjectContext<'_, impl ObjectAccess + ?Sized>) -> ReadResult<Self> {
        let name = context.decode::<Arc<[u8]>>()?;
        Ok(match &*name {
            b"None" => Self::None,
            b"All" => Self::All,
            _ => Self::Named(name),
        })
    }
}

/// Reads a Separation color space: `[/Separation name alternateSpace tintTransform]`
impl FromPdfObject for SeparationColorSpace {
    fn from_pdf_object(context: ObjectContext<'_, impl ObjectAccess + ?Sized>) -> ReadResult<Self> {
        let mut array = context.array()?;
        let [_, _, _, _] = array.array() else {
            return Err(ColorSpaceError::InvalidColorSpace {
                description: format!(
                    "/Separation requires 4 elements, found {}",
                    array.array().len()
                ),
            }
            .into());
        };

        Ok(Self {
            colorant: array.at(1)?,
            alternate_space: array.at(2)?,
            tint_transform: array.at(3)?,
        })
    }
}

impl SeparationColorSpace {
    pub fn apply(&self, components: &[f32]) -> Result<Color, ColorSpaceError> {
        // The `/None` colorant paints nothing, regardless of the tint value.
        if self.colorant == SeparationColorant::None {
            return Ok(Color::TRANSPARENT);
        }

        let tint = components
            .first()
            .copied()
            .ok_or(ColorSpaceError::ComponentCountMismatch {
                expected: 1,
                found: components.len(),
            })?;
        let alt = self.tint_transform.apply(&[tint]).map_err(|e| {
            ColorSpaceError::Unsupported(format!("Separation tint transform failed: {e}"))
        })?;

        self.alternate_space.apply(&alt)
    }
}
