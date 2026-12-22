/// A PDF specification version (`major.minor`, such as `1.7` or `2.0`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Version {
    major: u8,
    minor: u8,
}

impl Version {
    /// Creates a PDF version with the given `major` and `minor` numbers.
    pub const fn new(major: u8, minor: u8) -> Self {
        Self { major, minor }
    }

    /// Returns the major version number.
    pub const fn major(&self) -> u8 {
        self.major
    }

    /// Returns the minor version number.
    pub const fn minor(&self) -> u8 {
        self.minor
    }
}
