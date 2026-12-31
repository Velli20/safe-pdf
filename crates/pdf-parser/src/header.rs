//! The header of a file, which states the version of PDF it is written in.

/// What the header line starts with, before the version.
pub const HEADER_PREFIX: &[u8] = b"%PDF-";

/// How far into a file its header may start.
const HEADER_SEARCH_LIMIT: usize = 1024;

/// The version the header of a file declares, which may be one that does not exist.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HeaderVersion {
    /// The number before the period.
    pub major: u8,
    /// The number after it.
    pub minor: u8,
}

impl HeaderVersion {
    /// Finds the header in the opening bytes of `file` and reads its version.
    ///
    /// The header is a comment line, so it is read as raw bytes rather than tokens. `None` when
    /// there is no header or its line holds anything but a version, which viewers tolerate.
    #[must_use]
    pub fn find(file: &[u8]) -> Option<Self> {
        let opening = file.get(..HEADER_SEARCH_LIMIT).unwrap_or(file);
        let start = opening
            .windows(HEADER_PREFIX.len())
            .position(|window| window == HEADER_PREFIX)?;
        // The line may end beyond the opening bytes.
        let line = file
            .get(start..)?
            .split(|byte| matches!(byte, b'\n' | b'\r'))
            .next()?;
        let version = str::from_utf8(line.strip_prefix(HEADER_PREFIX)?).ok()?;
        let (major, minor) = version.split_once('.')?;
        Some(Self {
            major: major.parse().ok()?,
            minor: minor.parse().ok()?,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_version() {
        let version = HeaderVersion::find(b"%PDF-1.7\n");
        assert_eq!(version, Some(HeaderVersion { major: 1, minor: 7 }));
    }

    #[test]
    fn skips_bytes_before_the_header() {
        let version = HeaderVersion::find(b"garbage before header\n%PDF-1.4\n");
        assert_eq!(version, Some(HeaderVersion { major: 1, minor: 4 }));
    }

    #[test]
    fn ignores_missing_and_malformed_headers() {
        for file in [
            b"%\xe2\xe3\xcf\xd3\n1 0 obj\n".as_slice(),
            b"%PDF-1.x",
            b"%PDF-1.\n1 0 obj\n",
        ] {
            assert_eq!(HeaderVersion::find(file), None);
        }
    }
}
