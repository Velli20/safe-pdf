//! Portable path geometry with deferred mapping into device coordinates.
use std::sync::Arc;

use pdf_graphics::{
    BoundsAccumulator,
    pdf_path::{PathVerb, PdfPath},
    point::Point,
    rect::Rect,
    transform::{Transform, TransformError},
};

#[derive(Clone)]
enum Geometry<'a> {
    Borrowed(&'a [PathVerb]),
    Shared(Arc<PdfPath>),
}

/// Immutable geometry mapped into logical device coordinates on demand.
///
/// The mapping affects geometry only, not stroke widths, dash lengths, or shaders.
/// Backend viewport scaling is applied separately. Shared paths retain their source
/// geometry when cloned or recorded, without allocating transformed PDF outlines.
#[derive(Clone)]
pub struct CanvasPath<'a> {
    geometry: Geometry<'a>,
    transform: Option<Transform>,
}

impl<'a> CanvasPath<'a> {
    /// Borrows a path that already uses logical device coordinates.
    pub fn device(path: &'a PdfPath) -> Self {
        Self::from_verbs(&path.verbs, None)
    }

    /// Borrows geometry with a source-to-device mapping, rejecting nonfinite matrices.
    /// Coordinates are validated when the verbs are consumed.
    pub fn transformed(path: &'a PdfPath, transform: Transform) -> Result<Self, TransformError> {
        transform.validate()?;
        Ok(Self::from_verbs(&path.verbs, Some(transform)))
    }

    /// Borrows verbs with an already validated source-to-device mapping.
    pub(crate) fn from_verbs(verbs: &'a [PathVerb], transform: Option<Transform>) -> Self {
        Self {
            geometry: Geometry::Borrowed(verbs),
            transform,
        }
    }

    /// Returns this path with its shared geometry retained, or `None` when it borrows verbs.
    pub(crate) fn to_shared(&self) -> Option<CanvasPath<'static>> {
        match &self.geometry {
            Geometry::Borrowed(_) => None,
            Geometry::Shared(path) => Some(CanvasPath {
                geometry: Geometry::Shared(Arc::clone(path)),
                transform: self.transform,
            }),
        }
    }

    /// Returns the source verbs without applying their mapping.
    pub(crate) fn source(&self) -> &[PathVerb] {
        match &self.geometry {
            Geometry::Borrowed(verbs) => verbs,
            Geometry::Shared(path) => &path.verbs,
        }
    }

    /// Returns the source-to-device mapping, or `None` for verbs in device coordinates.
    pub(crate) fn transform(&self) -> Option<Transform> {
        self.transform
    }

    /// Iterates over device-coordinate verbs without allocating an intermediate path.
    ///
    /// Returns an error for nonfinite source coordinates or mapping overflow.
    /// Finite singular transforms are allowed because no inverse is required.
    pub fn verbs(&self) -> impl Iterator<Item = Result<PathVerb, TransformError>> + '_ {
        self.source().iter().map(|verb| {
            let point = |x: f32, y: f32| {
                let point = Point::new(x, y);
                match &self.transform {
                    Some(transform) => transform.try_map_point(point),
                    None if x.is_finite() && y.is_finite() => Ok(point),
                    None => Err(TransformError::NonFinite),
                }
            };
            Ok(match *verb {
                PathVerb::MoveTo { x, y } => {
                    let p = point(x, y)?;
                    PathVerb::MoveTo { x: p.x, y: p.y }
                }
                PathVerb::LineTo { x, y } => {
                    let p = point(x, y)?;
                    PathVerb::LineTo { x: p.x, y: p.y }
                }
                PathVerb::QuadTo { x1, y1, x2, y2 } => {
                    let a = point(x1, y1)?;
                    let b = point(x2, y2)?;
                    PathVerb::QuadTo {
                        x1: a.x,
                        y1: a.y,
                        x2: b.x,
                        y2: b.y,
                    }
                }
                PathVerb::CubicTo {
                    x1,
                    y1,
                    x2,
                    y2,
                    x3,
                    y3,
                } => {
                    let a = point(x1, y1)?;
                    let b = point(x2, y2)?;
                    let c = point(x3, y3)?;
                    PathVerb::CubicTo {
                        x1: a.x,
                        y1: a.y,
                        x2: b.x,
                        y2: b.y,
                        x3: c.x,
                        y3: c.y,
                    }
                }
                PathVerb::Close => PathVerb::Close,
            })
        })
    }

    /// Returns the rectangle this path covers when it is one subpath of four corners whose
    /// edges stay horizontal and vertical after mapping through `to_pixels`.
    ///
    /// The subpath may end with a segment back to its first corner and may be closed;
    /// curves, further subpaths, or more corners yield `None`.
    pub fn axis_aligned_rect(&self, to_pixels: &Transform) -> Result<Option<Rect>, TransformError> {
        let mut corners = [Point::default(); 5];
        let mut len = 0_usize;
        let mut closed = false;
        for verb in self.verbs() {
            let point = match verb? {
                _ if closed => return Ok(None),
                PathVerb::MoveTo { x, y } if len == 0 => Point::new(x, y),
                PathVerb::LineTo { x, y } if len > 0 => Point::new(x, y),
                PathVerb::Close if len > 0 => {
                    closed = true;
                    continue;
                }
                _ => return Ok(None),
            };
            let Some(corner) = corners.get_mut(len) else {
                return Ok(None);
            };
            *corner = to_pixels.try_map_point(point)?;
            len = len.saturating_add(1);
        }
        let [a, b, c, d] = match (len, corners) {
            (4, [a, b, c, d, _]) => [a, b, c, d],
            (5, [a, b, c, d, e]) if e == a => [a, b, c, d],
            _ => return Ok(None),
        };
        let horizontal_first = a.y == b.y && b.x == c.x && c.y == d.y && d.x == a.x;
        let vertical_first = a.x == b.x && b.y == c.y && c.x == d.x && d.y == a.y;
        Ok((horizontal_first || vertical_first).then(|| {
            Rect {
                left: a.x,
                top: a.y,
                right: c.x,
                bottom: c.y,
            }
            .normalized()
        }))
    }

    /// Returns conservative bounds of the mapped endpoints and control points under
    /// `to_pixels`, or `None` for empty geometry.
    pub fn bounds(&self, to_pixels: &Transform) -> Result<Option<Rect>, TransformError> {
        let mut bounds = BoundsAccumulator::new();
        for verb in self.verbs() {
            match verb? {
                PathVerb::MoveTo { x, y } | PathVerb::LineTo { x, y } => {
                    bounds.include(to_pixels.try_map_point(Point::new(x, y))?);
                }
                PathVerb::QuadTo { x1, y1, x2, y2 } => {
                    bounds.include(to_pixels.try_map_point(Point::new(x1, y1))?);
                    bounds.include(to_pixels.try_map_point(Point::new(x2, y2))?);
                }
                PathVerb::CubicTo {
                    x1,
                    y1,
                    x2,
                    y2,
                    x3,
                    y3,
                } => {
                    bounds.include(to_pixels.try_map_point(Point::new(x1, y1))?);
                    bounds.include(to_pixels.try_map_point(Point::new(x2, y2))?);
                    bounds.include(to_pixels.try_map_point(Point::new(x3, y3))?);
                }
                PathVerb::Close => {}
            }
        }
        Ok(bounds.finish())
    }

    /// Borrows the same source geometry with `transform` applied after this path's mapping.
    ///
    /// The mappings are composed rather than applied in turn, so no intermediate path is
    /// allocated. Rejects a nonfinite composed matrix.
    pub fn remapped(&self, transform: &Transform) -> Result<CanvasPath<'_>, TransformError> {
        let mut composed = self.transform.unwrap_or_else(Transform::identity);
        composed.concat(transform);
        composed.validate()?;
        Ok(CanvasPath::from_verbs(self.source(), Some(composed)))
    }

    /// Appends the mapped verbs to `target`, validating all mapped coordinates.
    pub fn extend_into(&self, target: &mut PdfPath) -> Result<(), TransformError> {
        for verb in self.verbs() {
            match verb? {
                PathVerb::MoveTo { x, y } => target.move_to(x, y),
                PathVerb::LineTo { x, y } => target.line_to(x, y),
                PathVerb::QuadTo { x1, y1, x2, y2 } => target.quad_to(x1, y1, x2, y2),
                PathVerb::CubicTo {
                    x1,
                    y1,
                    x2,
                    y2,
                    x3,
                    y3,
                } => target.curve_to(x1, y1, x2, y2, x3, y3),
                PathVerb::Close => target.close(),
            }
        }
        Ok(())
    }
}

impl CanvasPath<'static> {
    /// Retains shared geometry with a source-to-device mapping.
    /// Rejects nonfinite matrices; coordinates are validated when verbs are consumed.
    pub fn shared(
        path: impl Into<Arc<PdfPath>>,
        transform: Transform,
    ) -> Result<Self, TransformError> {
        transform.validate()?;
        Ok(Self {
            geometry: Geometry::Shared(path.into()),
            transform: Some(transform),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A small shaded glyph outline maps to tight pixel bounds, so its shading raster
    /// covers only those pixels; empty geometry has no bounds.
    #[test]
    fn bounds_cover_mapped_points_of_small_path() {
        let mut glyph = PdfPath::default();
        glyph.move_to(1.0, 1.0);
        glyph.curve_to(1.0, 3.0, 4.0, 4.0, 5.0, 2.0);
        glyph.line_to(2.0, 0.5);
        glyph.close();
        let path =
            CanvasPath::transformed(&glyph, Transform::from_translate(100.0, 200.0)).unwrap();
        let to_pixels = Transform::from_scale(2.0, 2.0);
        assert_eq!(
            path.bounds(&to_pixels).unwrap(),
            Some(Rect {
                left: 202.0,
                top: 401.0,
                right: 210.0,
                bottom: 408.0,
            })
        );
        let empty = PdfPath::default();
        assert_eq!(CanvasPath::device(&empty).bounds(&to_pixels).unwrap(), None);
    }
}
