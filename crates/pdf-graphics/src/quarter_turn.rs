//! Rotations by multiples of 90 degrees.

/// A clockwise rotation by a multiple of 90 degrees, as pages are displayed with.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum QuarterTurn {
    /// Upright.
    #[default]
    None,
    /// A quarter turn.
    Clockwise90,
    /// Upside down.
    Half,
    /// Three quarter turns.
    Clockwise270,
}

impl QuarterTurn {
    /// Returns the rotation by `count` clockwise quarter turns, counterclockwise when negative.
    pub const fn from_count(count: i32) -> Self {
        match count.rem_euclid(4) {
            1 => Self::Clockwise90,
            2 => Self::Half,
            3 => Self::Clockwise270,
            _ => Self::None,
        }
    }

    /// Returns the clockwise rotation by `degrees`, or `None` unless it is a multiple of 90.
    pub const fn from_degrees(degrees: i32) -> Option<Self> {
        if degrees % 90 == 0 {
            Some(Self::from_count(degrees / 90))
        } else {
            None
        }
    }

    /// Returns this rotation followed by `turn`.
    #[must_use]
    pub fn then(self, turn: Self) -> Self {
        let degrees = self.degrees().saturating_add(turn.degrees());
        Self::from_count(i32::from(degrees / 90))
    }

    /// Returns the clockwise rotation in degrees, from 0 to 270.
    pub const fn degrees(self) -> u16 {
        match self {
            Self::None => 0,
            Self::Clockwise90 => 90,
            Self::Half => 180,
            Self::Clockwise270 => 270,
        }
    }
}
