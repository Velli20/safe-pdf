//! Indirect PDF object identifiers.

/// Identifies one indirect object in a PDF file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct ObjectId {
    /// The indirect object number.
    pub number: u32,
    /// The indirect generation number.
    pub generation: u16,
}

impl ObjectId {
    /// Creates an indirect object identifier.
    pub fn new(number: u32, generation: u16) -> Self {
        Self { number, generation }
    }

    /// Returns the indirect object number.
    pub fn number(self) -> u32 {
        self.number
    }

    /// Returns the generation number associated with the object.
    pub fn generation(self) -> u16 {
        self.generation
    }
}
