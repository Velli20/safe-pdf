use pdf_object_reader::{FromPdfObject, ObjectAccess, ObjectContext, ObjectHandle, ReadResult};

use pdf_content_stream::ContentStream;
use pdf_graphics::{color::Color, rect::Rect, transform::Transform};
use pdf_shading::model::Shading;

use crate::{
    error::PdfPagesError, external_graphics_state::ExternalGraphicsState, resources::Resources,
};

/// PaintType for tiling patterns.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PaintType {
    /// Colored tiling pattern.
    Colored = 1,
    /// Uncolored tiling pattern.
    Uncolored = 2,
}

impl FromPdfObject for PaintType {
    fn from_pdf_object(context: ObjectContext<'_, impl ObjectAccess + ?Sized>) -> ReadResult<Self> {
        match i32::from_pdf_object(context)? {
            1 => Ok(PaintType::Colored),
            2 => Ok(PaintType::Uncolored),
            value => Err(PdfPagesError::InvalidPaintType { value }.into()),
        }
    }
}

/// Represents the type of a PDF Pattern object.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PatternType {
    /// Tiling pattern.
    Tiling = 1,
    /// Shading pattern.
    Shading = 2,
}

impl FromPdfObject for PatternType {
    fn from_pdf_object(context: ObjectContext<'_, impl ObjectAccess + ?Sized>) -> ReadResult<Self> {
        match i32::from_pdf_object(context)? {
            1 => Ok(PatternType::Tiling),
            2 => Ok(PatternType::Shading),
            value => Err(PdfPagesError::InvalidPatternType { value }.into()),
        }
    }
}

/// Represents the `/TilingType` entry, which controls the spacing of tiles
/// in a tiling pattern.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TilingType {
    /// Constant spacing.
    ConstantSpacing = 1,
    /// No distortion.
    NoDistortion = 2,
    /// Constant spacing and faster tiling.
    ConstantSpacingFast = 3,
}

impl FromPdfObject for TilingType {
    fn from_pdf_object(context: ObjectContext<'_, impl ObjectAccess + ?Sized>) -> ReadResult<Self> {
        match i32::from_pdf_object(context)? {
            1 => Ok(TilingType::ConstantSpacing),
            2 => Ok(TilingType::NoDistortion),
            3 => Ok(TilingType::ConstantSpacingFast),
            value => Err(PdfPagesError::InvalidTilingType { value }.into()),
        }
    }
}

/// A tiling pattern, which consists of a small graphical figure (a "pattern cell")
/// that is replicated at fixed intervals to fill an area.
pub struct TilingPattern {
    /// Specifies how the pattern's color is determined.
    pub paint_type: PaintType,
    /// Controls how the spacing of tiles is adjusted.
    pub tiling_type: TilingType,
    /// The bounding box of the pattern cell, defining its size.
    pub bbox: Rect,
    /// The horizontal spacing between adjacent tiles.
    pub x_step: f32,
    /// The vertical spacing between adjacent tiles.
    pub y_step: f32,
    /// An optional transformation matrix to be applied to the pattern.
    pub matrix: Option<Transform>,
    /// A dictionary of resources required by the pattern's content stream.
    pub resources: ObjectHandle<Resources>,
    /// The content stream that defines the graphics of the pattern cell.
    pub content_stream: ContentStream,
}

impl TilingPattern {
    /// Returns the horizontal and vertical spacing between adjacent tiles.
    pub const fn step(&self) -> [f32; 2] {
        [self.x_step, self.y_step]
    }

    /// Returns the color the cell is painted in when the pattern is selected together
    /// with `color`: `color` itself for an uncolored pattern, or `None` for a colored
    /// pattern, whose cell sets its own colors.
    pub const fn cell_color(&self, color: Color) -> Option<Color> {
        match self.paint_type {
            PaintType::Colored => None,
            PaintType::Uncolored => Some(color),
        }
    }
}

/// Represents a PDF Pattern object, which can be either a tiling pattern or a shading pattern.
///
/// Patterns are used as "colors" for filling or stroking paths, allowing for repeating
/// graphical figures or smooth color transitions (gradients) to be used.
#[allow(clippy::large_enum_variant)]
pub enum Pattern {
    /// A tiling pattern, which replicates a pattern cell at fixed intervals.
    Tiling(TilingPattern),
    /// A shading pattern, which defines a smooth transition between colors across an area.
    Shading {
        /// The shading object that defines the gradient fill.
        shading: Shading,
        /// An optional transformation matrix to be applied to the pattern.
        matrix: Option<Transform>,
        /// An optional external graphics state to apply when painting the pattern.
        ext_g_state: Option<ExternalGraphicsState>,
    },
}

impl Pattern {
    /// Returns the matrix mapping pattern space into the parent stream's default user space.
    pub fn matrix(&self) -> Option<&Transform> {
        match self {
            Self::Tiling(TilingPattern { matrix, .. }) | Self::Shading { matrix, .. } => {
                matrix.as_ref()
            }
        }
    }
}

impl FromPdfObject for Pattern {
    fn from_pdf_object(
        mut context: ObjectContext<'_, impl ObjectAccess + ?Sized>,
    ) -> ReadResult<Self> {
        // Tiling patterns are streams and shading patterns are dictionaries; both expose the same entries.
        let mut entries = context.entries()?;
        let matrix = entries.optional::<Transform>(b"Matrix")?;
        match entries.required::<PatternType>(b"PatternType")? {
            PatternType::Tiling => {
                let paint_type = entries.required(b"PaintType")?;
                let tiling_type = entries.required(b"TilingType")?;
                let bbox = entries.required::<Rect>(b"BBox")?.normalized();
                let x_step = entries.required(b"XStep")?;
                let y_step = entries.required(b"YStep")?;
                // Keep a deferred handle so resources that refer back to this pattern can finish decoding.
                let resources = entries
                    .optional::<ObjectHandle<Resources>>(b"Resources")?
                    .unwrap_or_else(|| ObjectHandle::from(Resources::default()));
                Ok(Pattern::Tiling(TilingPattern {
                    paint_type,
                    tiling_type,
                    bbox,
                    x_step,
                    y_step,
                    matrix,
                    resources,
                    content_stream: context.decode::<ContentStream>()?,
                }))
            }
            PatternType::Shading => Ok(Pattern::Shading {
                shading: entries.required::<Shading>(b"Shading")?,
                matrix,
                ext_g_state: entries.optional::<ExternalGraphicsState>(b"ExtGState")?,
            }),
        }
    }
}
