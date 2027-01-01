//! ZIP archives.

use std::io::Write;

use flate2::{Compression, Crc, write::DeflateEncoder};

use crate::error::ExportError;

/// The version of the format that compressed files need, 2.0.
const VERSION: u16 = 20;
/// Names are in UTF-8.
const FLAGS: u16 = 1 << 11;
/// The first of January 1980, the earliest date there is. The time of writing is not known here.
const DATE: u16 = (1 << 5) | 1;
/// The time on that day.
const TIME: u16 = 0;

/// How a file is stored.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Storage {
    /// As it is, for what is compressed already.
    Plain,
    /// Compressed.
    Deflated,
}

impl Storage {
    /// The number of the compression method.
    fn method(self) -> u16 {
        match self {
            Self::Plain => 0,
            Self::Deflated => 8,
        }
    }
}

/// An archive in memory.
#[derive(Default)]
pub(crate) struct ZipArchive {
    /// The files written so far.
    data: Vec<u8>,
    /// The directory that follows them.
    directory: Vec<u8>,
    /// How many files there are.
    count: u16,
}

impl ZipArchive {
    /// Adds a file called `name`.
    pub(crate) fn add(
        &mut self,
        name: &str,
        content: &[u8],
        storage: Storage,
    ) -> Result<(), ExportError> {
        let compressed = match storage {
            Storage::Plain => None,
            Storage::Deflated => {
                let mut encoder = DeflateEncoder::new(Vec::new(), Compression::default());
                encoder.write_all(content)?;
                Some(encoder.finish()?)
            }
        };
        let stored = compressed.as_deref().unwrap_or(content);
        let mut checksum = Crc::new();
        checksum.update(content);

        // The entry in the directory repeats what is before the file.
        let mut entry = Vec::new();
        for field in [VERSION, FLAGS, storage.method(), TIME, DATE] {
            entry.extend(field.to_le_bytes());
        }
        entry.extend(checksum.sum().to_le_bytes());
        entry.extend(size(stored.len())?);
        entry.extend(size(content.len())?);
        let name_length = u16::try_from(name.len()).map_err(|_| ExportError::TooLarge)?;
        entry.extend(name_length.to_le_bytes());
        entry.extend([0; 2]);

        let offset = size(self.data.len())?;
        self.data.extend(b"PK\x03\x04");
        self.data.extend(&entry);
        self.data.extend(name.as_bytes());
        self.data.extend(stored);

        self.directory.extend(b"PK\x01\x02");
        self.directory.extend(VERSION.to_le_bytes());
        self.directory.extend(&entry);
        // No comment, the first disk, and no attributes.
        self.directory.extend([0; 10]);
        self.directory.extend(offset);
        self.directory.extend(name.as_bytes());
        self.count = self.count.checked_add(1).ok_or(ExportError::TooLarge)?;
        Ok(())
    }

    /// Ends the archive and returns it.
    pub(crate) fn finish(mut self) -> Result<Vec<u8>, ExportError> {
        let start = size(self.data.len())?;
        let length = size(self.directory.len())?;
        self.data.append(&mut self.directory);
        self.data.extend(b"PK\x05\x06");
        self.data.extend([0; 4]);
        self.data.extend(self.count.to_le_bytes());
        self.data.extend(self.count.to_le_bytes());
        self.data.extend(length);
        self.data.extend(start);
        self.data.extend([0; 2]);
        Ok(self.data)
    }
}

/// A size or offset as it is stored.
fn size(size: usize) -> Result<[u8; 4], ExportError> {
    let size = u32::try_from(size).map_err(|_| ExportError::TooLarge)?;
    Ok(size.to_le_bytes())
}
