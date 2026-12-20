//! Color-stop sampling helpers for PDF shadings.

use std::sync::Arc;

use num_traits::ToPrimitive;
use pdf_color_space::color_space::ColorSpace;
use pdf_function::function::Function;
use pdf_graphics::{color::Color, interval::Interval};
use pdf_image::ImageRasterError;

use crate::{error::PdfShadingError, mesh_decoder::MeshDecoderError};

/// A collection of sampled colors and normalized positions for gradient-style shadings.
#[derive(Debug, Clone, PartialEq)]
pub struct ColorStops {
    /// The colors at each stop position.
    pub colors: Arc<[Color]>,
    /// The normalized stop positions in the inclusive `0.0..=1.0` range.
    pub positions: Arc<[f32]>,
}

impl ColorStops {
    /// Fewest evenly spaced color stops sampled from a function.
    const MIN_COLOR_STOPS: u16 = 16;

    /// Most evenly spaced color stops sampled from a function with a detailed sample table.
    const MAX_COLOR_STOPS: u16 = 256;

    /// Samples a shading function across a shading domain into discrete color stops.
    ///
    /// The function is sampled at evenly spaced positions and on both sides of each
    /// breakpoint inside the domain, so a stitching function keeps every segment
    /// however many it has. Both samples of a breakpoint share its position, which
    /// makes the handover a hard edge. A function with a sample table gets one
    /// position per sample, up to [`Self::MAX_COLOR_STOPS`], so a table that
    /// repeats a pattern many times is not aliased by a coarse grid.
    pub fn from_function(
        function: &Function,
        color_space: &ColorSpace,
        domain: Interval,
    ) -> Result<Self, PdfShadingError> {
        Self::from_functions(std::slice::from_ref(function), color_space, domain)
    }

    /// Samples one 1-in n-out function or `n` 1-in 1-out functions across `domain`
    /// into discrete color stops.
    pub(crate) fn from_functions(
        functions: &[Function],
        color_space: &ColorSpace,
        domain: Interval,
    ) -> Result<Self, PdfShadingError> {
        if !domain.is_increasing() {
            return Err(PdfShadingError::InvalidDomain(domain));
        }

        let resolution = functions
            .iter()
            .map(Function::sample_resolution)
            .max()
            .unwrap_or(0);
        let grid_len = u16::try_from(resolution)
            .unwrap_or(Self::MAX_COLOR_STOPS)
            .clamp(Self::MIN_COLOR_STOPS, Self::MAX_COLOR_STOPS);
        let breakpoints = merged_breakpoints(functions);
        let capacity = usize::from(grid_len).saturating_add(breakpoints.len().saturating_mul(2));
        let mut positions = Vec::with_capacity(capacity);
        let mut colors = Vec::with_capacity(capacity);
        let mut sample = |t: f32, x: f32| -> Result<(), PdfShadingError> {
            let components = apply_functions(functions, x)?;
            colors.push(color_space.apply(&components)?);
            positions.push(t);
            Ok(())
        };

        let denominator = f32::from(grid_len.saturating_sub(1));
        let mut grid = (0..grid_len).map(|i| f32::from(i) / denominator).peekable();
        // Malformed /Bounds may be out of order; breakpoints behind the last one are
        // skipped so the positions stay sorted.
        let mut last = 0.0;
        for &b in &breakpoints {
            let Some(t) = domain
                .normalize(b)
                .filter(|_| domain.min < b && b < domain.max)
                .filter(|t| *t >= last)
            else {
                continue;
            };
            while let Some(g) = grid.next_if(|g| *g < t) {
                sample(g, domain.lerp(g))?;
            }
            // An input exactly on a bound selects the next segment, so the segment
            // ending there is sampled just below it.
            sample(t, b.next_down())?;
            sample(t, b)?;
            last = t;
        }
        for g in grid {
            sample(g, domain.lerp(g))?;
        }

        Ok(Self {
            colors: colors.into(),
            positions: positions.into(),
        })
    }

    /// Returns stops that paint nothing past each end that does not extend.
    ///
    /// Each such end gets a transparent hard stop. Backends pad past the end stops, so
    /// the area beyond that end stays unpainted instead of taking the end color.
    pub fn bounded(&self, extend: [bool; 2]) -> Self {
        let [extend_start, extend_end] = extend;
        if extend_start && extend_end {
            return self.clone();
        }
        let start = (!extend_start).then_some((0.0, Color::TRANSPARENT));
        let end = (!extend_end).then_some((1.0, Color::TRANSPARENT));
        let (positions, colors): (Vec<f32>, Vec<Color>) = start
            .into_iter()
            .chain(
                self.positions
                    .iter()
                    .copied()
                    .zip(self.colors.iter().copied()),
            )
            .chain(end)
            .unzip();
        Self {
            colors: colors.into(),
            positions: positions.into(),
        }
    }

    /// Returns the stops mirrored around the middle, so position `p` moves to `1 - p`.
    ///
    /// A gradient drawn from its end to its start with these stops paints the same
    /// colors as the original.
    pub fn reversed(&self) -> Self {
        Self {
            colors: self.colors.iter().rev().copied().collect(),
            positions: self
                .positions
                .iter()
                .rev()
                .map(|position| 1.0 - position)
                .collect(),
        }
    }

    /// Returns the stops with every color channel clamped to `[0.0, 1.0]`.
    pub(crate) fn clamped(&self) -> Self {
        Self {
            colors: self.colors.iter().map(|color| color.clamped()).collect(),
            positions: Arc::clone(&self.positions),
        }
    }

    /// Checks that there are at least two stops, with valid colors and ordered positions
    /// between zero and one.
    pub(crate) fn validate(&self) -> Result<(), ImageRasterError> {
        let Self { colors, positions } = self;
        if positions.len() != colors.len()
            || positions.len() < 2
            || !positions.is_sorted()
            || !positions
                .iter()
                .all(|position| (0.0..=1.0).contains(position))
            || !colors.iter().all(Color::is_valid)
        {
            return Err(ImageRasterError::InvalidInput(
                "gradient stops or coordinates",
            ));
        }
        Ok(())
    }

    /// Returns the color at the gradient parameter `t`, padding past the end stops.
    ///
    /// Where stops share a position, the last of them applies from it.
    pub(crate) fn color_at(&self, t: f64) -> Color {
        let end = self
            .positions
            .partition_point(|position| f64::from(*position) <= t);
        let start = end.checked_sub(1).and_then(|start| self.stop(start));
        match (start, self.stop(end)) {
            (Some((start, from)), Some((end, to))) => {
                let fraction = (t - f64::from(start)) / f64::from(end - start);
                from.lerp(to, fraction.to_f32().unwrap_or_default())
            }
            (Some((_, color)), None) | (None, Some((_, color))) => color,
            (None, None) => Color::TRANSPARENT,
        }
    }

    /// Returns the position and color of the stop at `index`.
    fn stop(&self, index: usize) -> Option<(f32, Color)> {
        Some((*self.positions.get(index)?, *self.colors.get(index)?))
    }
}

/// Maps an interpolated mesh vertex parameter `t` through a shading's `/Function`
/// and `/ColorSpace`.
#[derive(Debug, Clone, PartialEq)]
pub enum MeshColorRamp {
    /// A constant color used when the `/Decode` parameter range is degenerate.
    Constant(Color),
    /// Sampled color stops across a strictly increasing parameter interval.
    Sampled {
        /// Inclusive parameter interval covered by `stops`.
        domain: Interval,
        /// Sampled colors ordered from `domain.min` to `domain.max`.
        stops: ColorStops,
    },
}

impl MeshColorRamp {
    /// Samples `functions` and `color_space` across the `/Decode` parameter range `[a, b]`.
    pub(crate) fn from_functions(
        functions: &[Function],
        color_space: &ColorSpace,
        [a, b]: [f32; 2],
    ) -> Result<Self, PdfShadingError> {
        let (min, max) = if a <= b { (a, b) } else { (b, a) };
        if min == max {
            let components = apply_functions(functions, min)?;
            return Ok(Self::Constant(color_space.apply(&components)?));
        }
        let domain = Interval::new(min, max);
        let stops = ColorStops::from_functions(functions, color_space, domain)?;
        Ok(Self::Sampled { domain, stops })
    }

    /// Returns the color for parameter `t`, clamping to the ramp endpoints.
    pub fn color_at(&self, t: f32) -> Color {
        match self {
            Self::Constant(color) => *color,
            Self::Sampled { domain, stops } => {
                let normalized = (f64::from(t) - f64::from(domain.min))
                    / (f64::from(domain.max) - f64::from(domain.min));
                stops.color_at(normalized)
            }
        }
    }
}

/// Evaluates one 1-in n-out function or `n` 1-in 1-out functions at `x`.
fn apply_functions(functions: &[Function], x: f32) -> Result<Vec<f32>, PdfShadingError> {
    match functions {
        [] => Err(MeshDecoderError::MissingFunctionColorComponent.into()),
        [function] => Ok(function.apply(&[x])?),
        functions => functions
            .iter()
            .map(|function| {
                let output = function.apply(&[x])?;
                Ok(*output
                    .first()
                    .ok_or(MeshDecoderError::MissingFunctionColorComponent)?)
            })
            .collect(),
    }
}

/// Returns the sorted breakpoints of one or more 1-in shading functions.
fn merged_breakpoints(functions: &[Function]) -> Vec<f32> {
    match functions {
        [] => Vec::new(),
        [function] => function.breakpoints(),
        functions => {
            let mut breakpoints: Vec<f32> =
                functions.iter().flat_map(Function::breakpoints).collect();
            breakpoints.sort_by(f32::total_cmp);
            breakpoints.dedup();
            breakpoints
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pdf_function::{exponential_interpolation::ExponentialFunction, function::Function};

    #[test]
    fn explicit_domain_includes_both_endpoints() {
        let function = Function::Exponential(ExponentialFunction::new(
            vec![0.0; 3],
            vec![0.1; 3],
            1.0,
            Interval::new(0.0, 10.0),
        ));
        let stops =
            ColorStops::from_function(&function, &ColorSpace::DeviceRGB, Interval::new(2.0, 8.0))
                .unwrap();

        assert_eq!(stops.positions.first(), Some(&0.0));
        assert_eq!(stops.positions.last(), Some(&1.0));
        assert_eq!(stops.colors.first(), Some(&Color::from_rgb(0.2, 0.2, 0.2)));
        assert_eq!(stops.colors.last(), Some(&Color::from_rgb(0.8, 0.8, 0.8)));
    }

    #[test]
    fn detailed_sample_table_is_not_aliased() {
        use pdf_object_reader::{
            Dictionary, EmptySource, ObjectReader, StreamObject, object_variant::ObjectVariant,
            pdf_array::PdfArray,
        };

        // Eight troughs of a 64-sample triangle wave in a 512-sample table.
        let samples: Vec<u8> = (0..512u16)
            .map(|i| u8::try_from((i % 64).abs_diff(32) * 8).unwrap_or(u8::MAX))
            .collect();
        let numbers = |values: &[i64]| {
            ObjectVariant::Array(PdfArray::new(
                values
                    .iter()
                    .copied()
                    .map(ObjectVariant::Integer)
                    .collect::<Vec<_>>(),
            ))
        };
        let dictionary = Dictionary::from_iter([
            (Vec::from(b"FunctionType"), ObjectVariant::Integer(0)),
            (Vec::from(b"Domain"), numbers(&[0, 1])),
            (Vec::from(b"Range"), numbers(&[0, 1])),
            (Vec::from(b"Size"), numbers(&[512])),
            (Vec::from(b"BitsPerSample"), ObjectVariant::Integer(8)),
        ]);
        let stream = ObjectVariant::Stream(StreamObject::new(1, 0, dictionary, samples));
        let function = ObjectReader::new(EmptySource)
            .read::<Function>(&stream)
            .unwrap();

        let stops =
            ColorStops::from_function(&function, &ColorSpace::DeviceGray, Interval::UNIT).unwrap();

        for trough in 0..8u8 {
            let center = (32.0 + 64.0 * f32::from(trough)) / 511.0;
            assert!(
                stops
                    .positions
                    .iter()
                    .zip(stops.colors.iter())
                    .any(
                        |(position, color)| (position - center).abs() < 1.0 / 64.0 && color.r < 0.1
                    ),
                "trough {trough} is missing from the stops"
            );
        }
    }

    #[test]
    fn duplicate_stops_choose_last_color_at_boundary() {
        let colors = [
            Color::from_rgb(1.0, 0.0, 0.0),
            Color::from_rgb(0.0, 1.0, 0.0),
            Color::from_rgb(0.0, 0.0, 1.0),
        ];
        let stops = ColorStops {
            colors: colors.into(),
            positions: [0.0, 0.5, 0.5].into(),
        };
        assert_eq!(stops.color_at(0.5).to_rgba8(), [0, 0, 255, 255]);
    }

    #[test]
    fn rejects_invalid_stops() {
        let colors = [
            Color::from_rgb(0.0, 0.0, 0.0),
            Color::from_rgb(1.0, 1.0, 1.0),
        ];
        let stops = |positions: &[f32], colors: [Color; 2]| ColorStops {
            colors: colors.into(),
            positions: positions.into(),
        };
        for positions in [
            vec![],
            vec![0.0],
            vec![0.0, 0.5, 1.0],
            vec![1.0, 0.0],
            vec![-0.1, 1.0],
            vec![0.0, 1.1],
            vec![0.0, f32::NAN],
        ] {
            assert!(stops(&positions, colors).validate().is_err());
        }
        let mut invalid = colors;
        if let Some(color) = invalid.first_mut() {
            color.a = f32::NAN;
        }
        assert!(stops(&[0.0, 1.0], invalid).validate().is_err());
        assert!(stops(&[0.5, 0.5], colors).validate().is_ok());
    }

    #[test]
    fn interpolates_straight_alpha_and_extends_endpoint_colors() {
        let colors = [
            Color::from_rgba(1.0, 0.0, 0.0, 0.0),
            Color::from_rgba(0.0, 0.0, 1.0, 1.0),
        ];
        let stops = ColorStops {
            colors: colors.into(),
            positions: [0.25, 0.75].into(),
        };
        assert_eq!(stops.color_at(0.5).to_rgba8(), [128, 0, 128, 128]);
        assert_eq!(stops.color_at(0.0).to_rgba8(), [255, 0, 0, 0]);
        assert_eq!(stops.color_at(1.0).to_rgba8(), [0, 0, 255, 255]);
    }
}
