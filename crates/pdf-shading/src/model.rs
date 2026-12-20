//! Public PDF shading model types.

use pdf_color_space::color_space::ColorSpace;
use pdf_graphics::{color::Color, point::Point, rect::Rect};
use pdf_object_reader::{FromPdfObject, ObjectAccess, ObjectContext, ReadResult};

use crate::{
    color_stops::MeshColorRamp, error::PdfShadingError, function_shading::FunctionShading,
    gradient_shading::GradientShading,
};

/// The `/ShadingType` discriminator used by PDF shading dictionaries.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(i32)]
pub enum ShadingType {
    /// Type 1 function-based shading.
    FunctionBased = 1,
    /// Type 2 axial shading.
    Axial = 2,
    /// Type 3 radial shading.
    Radial = 3,
    /// Type 4 free-form Gouraud-shaded triangle mesh.
    FreeFormTriangleMesh = 4,
    /// Type 5 lattice-form Gouraud-shaded triangle mesh.
    LatticeFormTriangleMesh = 5,
    /// Type 6 Coons patch mesh shading.
    CoonsPatchMesh = 6,
    /// Type 7 tensor-product patch mesh shading.
    TensorProductPatchMesh = 7,
}

impl std::fmt::Display for ShadingType {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let name = match self {
            Self::FunctionBased => "FunctionBased",
            Self::Axial => "Axial",
            Self::Radial => "Radial",
            Self::FreeFormTriangleMesh => "FreeFormTriangleMesh",
            Self::LatticeFormTriangleMesh => "LatticeFormTriangleMesh",
            Self::CoonsPatchMesh => "CoonsPatchMesh",
            Self::TensorProductPatchMesh => "TensorProductPatchMesh",
        };
        f.write_str(name)
    }
}

/// Reads the numeric `/ShadingType` entry of a shading dictionary.
impl FromPdfObject for ShadingType {
    fn from_pdf_object(context: ObjectContext<'_, impl ObjectAccess + ?Sized>) -> ReadResult<Self> {
        match context.decode::<i32>()? {
            1 => Ok(Self::FunctionBased),
            2 => Ok(Self::Axial),
            3 => Ok(Self::Radial),
            4 => Ok(Self::FreeFormTriangleMesh),
            5 => Ok(Self::LatticeFormTriangleMesh),
            6 => Ok(Self::CoonsPatchMesh),
            7 => Ok(Self::TensorProductPatchMesh),
            value => Err(PdfShadingError::InvalidShadingType { value }.into()),
        }
    }
}

/// A parsed PDF shading object.
#[derive(Debug, Clone)]
pub enum Shading {
    /// Type 1 function-based shading.
    FunctionBased(FunctionShading),
    /// Type 2 axial shading.
    Axial {
        /// Gradient axis coordinates `[x0, y0, x1, y1]`.
        coords: [f32; 4],
        /// The color ramp along the axis.
        gradient: GradientShading,
    },
    /// Type 3 radial shading.
    Radial {
        /// Gradient circle coordinates `[x0, y0, r0, x1, y1, r1]`.
        coords: [f32; 6],
        /// The color ramp between the circles.
        gradient: GradientShading,
    },
    /// Type 4 free-form or Type 5 lattice-form Gouraud-shaded triangle mesh.
    TriangleMesh {
        /// The original mesh shading subtype.
        shading_type: ShadingType,
        /// The shading color space.
        color_space: ColorSpace,
        /// Background color painted where a shading pattern's mesh does not cover.
        background: Option<Color>,
        /// Optional mesh bounding box in shading space.
        bbox: Option<Rect>,
        /// Optional anti-aliasing preference.
        anti_alias: Option<bool>,
        /// Parsed vertex-colored or parametric triangles.
        triangles: MeshTriangles,
    },
    /// Type 6 or 7 patch mesh shading.
    PatchMesh {
        /// The original mesh shading subtype.
        shading_type: ShadingType,
        /// The shading color space.
        color_space: ColorSpace,
        /// Background color painted where a shading pattern's mesh does not cover.
        background: Option<Color>,
        /// Optional mesh bounding box in shading space.
        bbox: Option<Rect>,
        /// Optional anti-aliasing preference.
        anti_alias: Option<bool>,
        /// Parsed mesh patches.
        patches: MeshPatches,
    },
}

/// Decoded triangles of a Type 4 or Type 5 mesh shading.
#[derive(Debug, Clone)]
pub enum MeshTriangles {
    /// Vertices carry decoded colors in the shading color space.
    Direct(Vec<MeshTriangle<Color>>),
    /// Vertices carry scalar parameters interpolated across each triangle and
    /// mapped through `ramp`.
    Parametric {
        /// Triangles whose vertices hold scalar function parameters.
        triangles: Vec<MeshTriangle<f32>>,
        /// Sampled color ramp for the shading's `/Function`.
        ramp: MeshColorRamp,
    },
}

impl MeshTriangles {
    /// Returns `true` when the mesh contains no triangles.
    pub fn is_empty(&self) -> bool {
        match self {
            Self::Direct(triangles) => triangles.is_empty(),
            Self::Parametric { triangles, .. } => triangles.is_empty(),
        }
    }
}

/// Decoded patches of a Type 6 or Type 7 mesh shading.
#[derive(Debug, Clone)]
pub enum MeshPatches {
    /// Patch corners carry decoded colors in the shading color space.
    Direct(Vec<MeshPatch<Color>>),
    /// Patch corners carry scalar parameters bilinearly interpolated across each
    /// patch and mapped through `ramp`.
    Parametric {
        /// Patches whose corners hold scalar function parameters.
        patches: Vec<MeshPatch<f32>>,
        /// Sampled color ramp for the shading's `/Function`.
        ramp: MeshColorRamp,
    },
}

impl MeshPatches {
    /// Returns `true` when the mesh contains no patches.
    pub fn is_empty(&self) -> bool {
        match self {
            Self::Direct(patches) => patches.is_empty(),
            Self::Parametric { patches, .. } => patches.is_empty(),
        }
    }
}

/// A vertex in a PDF triangle mesh.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MeshVertex<C = Color> {
    /// The vertex position in shading space.
    pub point: Point,
    /// The decoded vertex color or scalar function parameter.
    pub color: C,
}

/// A Gouraud-shaded triangle from a PDF triangle mesh.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MeshTriangle<C = Color> {
    /// The triangle vertices in stream order.
    pub vertices: [MeshVertex<C>; 3],
}

/// A parsed patch from a PDF mesh shading.
#[derive(Debug, Clone)]
pub enum MeshPatch<C = Color> {
    /// A Coons patch with 12 control points and 4 corner colors or parameters.
    Coons {
        /// Boundary control points for the patch.
        control_points: [Point; 12],
        /// Corner colors or parameters ordered clockwise from the top-left corner.
        corner_colors: [C; 4],
    },
    /// A tensor-product patch with a 4x4 control net and 4 corner colors or parameters.
    Tensor {
        /// Control points of the 4x4 patch net in row-major order
        /// (`p00..p03`, `p10..p13`, `p20..p23`, `p30..p33`), reordered from
        /// the stream order that walks the boundary first.
        control_points: [Point; 16],
        /// Corner colors or parameters ordered clockwise from the top-left corner.
        corner_colors: [C; 4],
    },
}

impl Shading {
    /// Returns the shading color space.
    pub fn color_space(&self) -> &ColorSpace {
        match self {
            Self::FunctionBased(shading) => &shading.color_space,
            Self::Axial { gradient, .. } | Self::Radial { gradient, .. } => &gradient.color_space,
            Self::TriangleMesh { color_space, .. } | Self::PatchMesh { color_space, .. } => {
                color_space
            }
        }
    }

    /// Returns the color a shading pattern paints where the shading does not cover.
    pub fn background(&self) -> Option<Color> {
        match self {
            Self::FunctionBased(shading) => shading.background,
            Self::Axial { gradient, .. } | Self::Radial { gradient, .. } => gradient.background,
            Self::TriangleMesh { background, .. } | Self::PatchMesh { background, .. } => {
                *background
            }
        }
    }

    /// Returns the optional bounding box associated with this shading.
    pub fn bbox(&self) -> Option<&Rect> {
        match self {
            Self::FunctionBased(FunctionShading { bbox, .. })
            | Self::Axial {
                gradient: GradientShading { bbox, .. },
                ..
            }
            | Self::Radial {
                gradient: GradientShading { bbox, .. },
                ..
            }
            | Self::TriangleMesh { bbox, .. }
            | Self::PatchMesh { bbox, .. } => bbox.as_ref(),
        }
    }
}
