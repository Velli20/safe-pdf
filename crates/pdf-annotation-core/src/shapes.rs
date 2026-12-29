//! Backend-neutral vector outlines for annotations without native controls.
//!
//! Shapes use annotation-local top-left units so a host can draw them into the
//! entry's `size` box without interpreting quads, strokes, or line endings.
use std::sync::Arc;

use crate::{
    kind::AnnotationKind as Kind,
    models::{AnnotationContent, Point, Quad},
    pdf_data::{LineEndingStyle, PathGeometry},
    style::ResolvedStyle,
    text_markup::TextMarkup,
};
use pdf_graphics::{
    color::Color, pdf_path::PdfPath, polyline::Polyline, rect::Rect, size::Size,
    transform::Transform,
};
use serde::{Deserialize, Serialize};

/// Fill alpha of highlight quadrilaterals.
const HIGHLIGHT_ALPHA: f32 = 0.35;
/// Smallest line-ending decoration.
const MIN_DECORATION_SIZE: f32 = 3.0;
/// Line-ending decoration size relative to the stroke width.
const DECORATION_STROKE_SCALE: f32 = 3.0;

/// Fill and stroke of one shape.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "typescript", ts(export_to = "annotation_contract.ts"))]
pub struct ShapePaint {
    /// Outline color whose alpha is the outline opacity; `None` draws no outline.
    pub stroke: Option<Color>,
    /// Interior color whose alpha is the interior opacity; `None` leaves the interior unpainted.
    pub fill: Option<Color>,
    /// Outline width in local units.
    pub width: f32,
    /// Dash lengths, shared by the shapes of one annotation; `None` is solid.
    pub dash: Option<Arc<[f32]>>,
    /// Round caps and joins instead of the host default.
    pub round: bool,
}

impl ShapePaint {
    /// Unfilled outline in the style color at [`ResolvedStyle::stroke_width`] with its
    /// dash pattern. The host applies annotation opacity separately.
    fn outline(style: &ResolvedStyle) -> Self {
        Self {
            stroke: Some(style.color),
            fill: None,
            width: style.stroke_width(),
            dash: style.dash.as_deref().map(Arc::from),
            round: false,
        }
    }

    /// This paint with its interior filled in `fill`.
    fn filled(&self, fill: Option<Color>) -> Self {
        Self {
            fill,
            ..self.clone()
        }
    }
}

/// One primitive in annotation-local top-left units.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "typescript", ts(export_to = "annotation_contract.ts"))]
#[serde(tag = "shape", rename_all = "snake_case")]
pub enum Shape {
    /// Open polyline or closed polygon; a straight segment is two open vertices.
    Polyline {
        /// Vertices in drawing order and whether the outline closes back to the first.
        path: Polyline,
        /// Paint for the outline and interior.
        paint: ShapePaint,
    },
    /// Axis-aligned ellipse inscribed in its bounds.
    Ellipse {
        /// Enclosing rectangle.
        bounds: Rect,
        /// Paint for the outline and interior.
        paint: ShapePaint,
    },
}

impl Shape {
    /// Paint for the outline and interior.
    pub fn paint(&self) -> &ShapePaint {
        match self {
            Self::Polyline { paint, .. } | Self::Ellipse { paint, .. } => paint,
        }
    }

    /// The outline as a path, in the shape's own units.
    pub fn to_pdf_path(&self) -> PdfPath {
        match self {
            Self::Polyline { path, .. } => path.to_pdf_path(),
            Self::Ellipse { bounds, .. } => PdfPath::ellipse(bounds),
        }
    }
}

impl AnnotationContent {
    /// The local shapes of this content placed at page-space `bounds`, or `None` for kinds
    /// with native presentation. Shape-drawn kinds return `Some`, even with nothing to draw.
    pub fn shapes(&self, bounds: &Rect) -> Option<Vec<Shape>> {
        let style = &self.style;
        let local = Transform::page_to_local(Point::new(bounds.left, bounds.bottom));
        Some(match &self.payload {
            Kind::Highlight(quads) => TextMarkup::Highlight.shapes(quads, style, &local),
            Kind::Underline(quads) => TextMarkup::Underline.shapes(quads, style, &local),
            Kind::Squiggly(quads) => TextMarkup::Squiggly.shapes(quads, style, &local),
            Kind::StrikeOut(quads) => TextMarkup::StrikeOut.shapes(quads, style, &local),
            Kind::Ink(strokes) => {
                let paint = ShapePaint {
                    round: true,
                    ..ShapePaint::outline(style)
                };
                strokes
                    .iter()
                    .map(|stroke| Shape::Polyline {
                        path: stroke.transformed(&local),
                        paint: paint.clone(),
                    })
                    .collect()
            }
            Kind::Circle => vec![Shape::Ellipse {
                bounds: style.box_outline(bounds.size()),
                paint: ShapePaint::outline(style).filled(style.background),
            }],
            Kind::Square => vec![Shape::Polyline {
                path: Polyline::from(&style.box_outline(bounds.size())),
                paint: ShapePaint::outline(style).filled(style.background),
            }],
            Kind::Line(v) | Kind::PolyLine(v) | Kind::Polygon(v) => v.shapes(style, &local),
            _ => return None,
        })
    }
}

impl TextMarkup {
    /// One shape per quad, each in local units with this mark's paint.
    fn shapes(&self, quads: &[Quad], style: &ResolvedStyle, local: &Transform) -> Vec<Shape> {
        let paint = self.paint(style);
        quads
            .iter()
            .map(|quad| Shape::Polyline {
                path: self.outline(&quad.transformed(local)),
                paint: paint.clone(),
            })
            .collect()
    }

    /// A translucent style-color fill for highlights, else the style outline.
    fn paint(&self, style: &ResolvedStyle) -> ShapePaint {
        match self {
            Self::Highlight => ShapePaint {
                stroke: None,
                fill: Some(style.color.with_alpha(HIGHLIGHT_ALPHA)),
                width: 0.0,
                dash: None,
                round: false,
            },
            Self::Underline | Self::Squiggly | Self::StrikeOut => ShapePaint::outline(style),
        }
    }

    /// The geometry this mark draws for `quad`.
    fn outline(&self, quad: &Quad) -> Polyline {
        let [top_left, top_right, bottom_right, bottom_left] = quad.corners;
        match self {
            Self::Highlight => Polyline::from(quad),
            Self::Underline => Polyline::new(vec![bottom_left, bottom_right], false),
            Self::Squiggly => Polyline::squiggle(bottom_left, bottom_right),
            Self::StrikeOut => Polyline::new(
                vec![
                    top_left.lerp(bottom_left, 0.5),
                    top_right.lerp(bottom_right, 0.5),
                ],
                false,
            ),
        }
    }
}

impl ResolvedStyle {
    /// The outline, in local units, of a box of `size` stroked in this style: inset by half
    /// the stroke width so the stroke stays inside, collapsing rather than inverting when
    /// the box is thinner than the stroke.
    fn box_outline(&self, size: Size) -> Rect {
        let stroke = self.stroke_width();
        Rect::new(size.width.max(stroke), size.height.max(stroke)).inset(self.stroke_overhang())
    }
}

impl PathGeometry {
    /// Path outline in `style` followed by its endpoint decorations, in local units.
    fn shapes(&self, style: &ResolvedStyle, local: &Transform) -> Vec<Shape> {
        let outline = ShapePaint::outline(style);
        let path = self.vertices.transformed(local);
        let decorations = self.decorations(path.points(), &outline);
        let fill = path.is_closed().then_some(style.background).flatten();
        let mut shapes = Vec::with_capacity(3);
        shapes.push(Shape::Polyline {
            paint: outline.filled(fill),
            path,
        });
        shapes.extend(decorations.into_iter().flatten());
        shapes
    }

    /// The start and end decorations of the path through `points` in `outline`, or `None`
    /// without endings or two vertices. Each end is oriented by its neighbour, so two
    /// vertices suffice for both.
    fn decorations(
        &self,
        points: &[Point],
        outline: &ShapePaint,
    ) -> Option<impl Iterator<Item = Shape> + use<>> {
        let [start, end] = self.endings.as_ref()?;
        let [first, second] = points.first_chunk::<2>()?;
        let [penultimate, last] = points.last_chunk::<2>()?;
        let start = start.decoration(*first, *second, outline);
        let end = end.decoration(*last, *penultimate, outline);
        Some(start.into_iter().chain(end))
    }
}

impl LineEndingStyle {
    /// Decoration at `end`, oriented away from `adjacent`, in local units and sized by the
    /// width of `outline`; closed decorations are filled with its stroke color. `None` for
    /// styles that draw nothing.
    fn decoration(&self, end: Point, adjacent: Point, outline: &ShapePaint) -> Option<Shape> {
        let size = (outline.width * DECORATION_STROKE_SCALE).max(MIN_DECORATION_SIZE);
        let paint = |closed: bool| outline.filled(outline.stroke.filter(|_| closed));
        if matches!(self, Self::Circle) {
            // Rotation leaves a circle unchanged, so it is only centered on `end`.
            return Some(Shape::Ellipse {
                bounds: Rect::centered(end, Size::new(size, size)),
                paint: paint(true),
            });
        }
        // The outline is laid out with `end` at the origin and the line direction along +x.
        let mut placement = Transform::from_translate(end.x, end.y);
        placement.post_rotate((end.y - adjacent.y).atan2(end.x - adjacent.x));
        let path = self.outline(size)?.transformed(&placement);
        Some(Shape::Polyline {
            paint: paint(path.is_closed()),
            path,
        })
    }

    /// The unrotated outline of a `size`-wide decoration ending at the origin and pointing
    /// along +x; `None` for circles and styles that draw nothing.
    fn outline(&self, size: f32) -> Option<Polyline> {
        let half = size / 2.0;
        Some(match self {
            Self::Square => {
                Polyline::from(&Rect::centered(Point::default(), Size::new(size, size)))
            }
            Self::Diamond => Polyline::new(
                vec![
                    Point::new(0.0, -half),
                    Point::new(half, 0.0),
                    Point::new(0.0, half),
                    Point::new(-half, 0.0),
                ],
                true,
            ),
            Self::Butt => Polyline::new(vec![Point::new(0.0, -half), Point::new(0.0, half)], false),
            Self::Slash => Polyline::new(
                vec![Point::new(-half, -half), Point::new(half, half)],
                false,
            ),
            Self::ClosedArrow | Self::OpenArrow => Polyline::new(
                vec![
                    Point::new(-size, -half),
                    Point::new(0.0, 0.0),
                    Point::new(-size, half),
                ],
                matches!(self, Self::ClosedArrow),
            ),
            Self::Circle | Self::None | Self::Unknown(_) => return None,
        })
    }
}
