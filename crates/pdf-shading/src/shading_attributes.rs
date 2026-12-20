//! Entries shared by every type of shading dictionary.

use pdf_color_space::color_space::ColorSpace;
use pdf_graphics::{color::Color, rect::Rect};
use pdf_object_reader::{FromPdfObject, ObjectAccess, ObjectContext, ReadResult};

/// The entries every shading type has in common.
#[derive(Debug, Clone)]
pub struct ShadingAttributes {
    /// The shading color space.
    pub color_space: ColorSpace,
    /// Background color painted where a shading pattern does not cover.
    pub background: Option<Color>,
    /// Optional bounding box in shading space.
    pub bbox: Option<Rect>,
}

/// Reads the `/ColorSpace`, `/Background` and `/BBox` entries of a shading.
///
/// A malformed bounding box or background, or a background whose components the color
/// space rejects, is ignored rather than failing the shading.
impl FromPdfObject for ShadingAttributes {
    fn from_pdf_object(
        mut context: ObjectContext<'_, impl ObjectAccess + ?Sized>,
    ) -> ReadResult<Self> {
        let mut entries = context.entries()?;
        let color_space = entries.required::<ColorSpace>(b"ColorSpace")?;
        Ok(Self {
            background: entries
                .lenient::<Vec<f32>>(b"Background")
                .and_then(|components| color_space.apply(&components).ok()),
            bbox: entries
                .lenient::<Rect>(b"BBox")
                .map(|bbox| bbox.normalized()),
            color_space,
        })
    }
}
