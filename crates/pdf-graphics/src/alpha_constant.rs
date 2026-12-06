//! The PDF alpha constant (`CA` and `ca`).

/// A constant opacity from a `CA` or `ca` entry, always finite and within `[0.0, 1.0]`.
///
/// Serialized as its number; a deserialized number is clamped like [`Self::new`].
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(from = "f32", into = "f32"))]
pub struct AlphaConstant(f32);

impl AlphaConstant {
    /// Full opacity, the value of an absent entry.
    pub const OPAQUE: Self = Self(1.0);

    /// Returns the alpha constant for `value`, clamped to `[0.0, 1.0]`.
    ///
    /// A nonfinite value is opaque.
    pub const fn new(value: f32) -> Self {
        if value.is_finite() {
            Self(value.clamp(0.0, 1.0))
        } else {
            Self::OPAQUE
        }
    }

    /// Returns the opacity, from 0.0 to 1.0.
    pub const fn value(self) -> f32 {
        self.0
    }
}

impl Default for AlphaConstant {
    fn default() -> Self {
        Self::OPAQUE
    }
}

impl From<f32> for AlphaConstant {
    /// Clamps `value` into the alpha range, as [`AlphaConstant::new`] does.
    fn from(value: f32) -> Self {
        Self::new(value)
    }
}

impl From<AlphaConstant> for f32 {
    fn from(alpha: AlphaConstant) -> Self {
        alpha.value()
    }
}
