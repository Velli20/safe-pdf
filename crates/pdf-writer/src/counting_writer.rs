//! Byte-counting wrapper over [`std::io::Write`].

use std::io::Write;

use crate::error::WriteError;

/// Wraps a [`Write`] sink and tracks the exact cumulative byte offset written so far.
#[derive(Debug)]
pub struct CountingWriter<W> {
    inner: W,
    offset: u64,
}

impl<W> CountingWriter<W> {
    /// Creates a new counting writer starting at byte offset `0`.
    pub fn new(inner: W) -> Self {
        Self { inner, offset: 0 }
    }

    /// Creates a new counting writer starting at `initial_offset` (for incremental updates).
    pub fn with_offset(inner: W, initial_offset: u64) -> Self {
        Self {
            inner,
            offset: initial_offset,
        }
    }

    /// Returns the current byte offset from the start of the PDF file.
    pub fn offset(&self) -> u64 {
        self.offset
    }

    /// Returns a shared reference to the underlying writer.
    pub fn get_ref(&self) -> &W {
        &self.inner
    }

    /// Returns a mutable reference to the underlying writer.
    pub fn get_mut(&mut self) -> &mut W {
        &mut self.inner
    }

    /// Consumes this wrapper and returns the underlying writer.
    pub fn into_inner(self) -> W {
        self.inner
    }
}

impl<W: Write> CountingWriter<W> {
    /// Writes all bytes in `buf`, advancing the tracked byte offset with overflow checking.
    pub fn write_bytes(&mut self, buf: &[u8]) -> Result<(), WriteError> {
        let len = u64::try_from(buf.len()).map_err(|_| WriteError::OffsetOverflow)?;
        let next_offset = self
            .offset
            .checked_add(len)
            .ok_or(WriteError::OffsetOverflow)?;
        self.inner.write_all(buf)?;
        self.offset = next_offset;
        Ok(())
    }

    /// Writes a single byte, advancing the tracked byte offset with overflow checking.
    pub fn write_byte(&mut self, byte: u8) -> Result<(), WriteError> {
        self.write_bytes(&[byte])
    }

    /// Flushes the underlying writer.
    pub fn flush(&mut self) -> Result<(), WriteError> {
        self.inner.flush()?;
        Ok(())
    }
}

impl<W: Write> Write for CountingWriter<W> {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        let written = self.inner.write(buf)?;
        let len = u64::try_from(written)
            .map_err(|_| std::io::Error::new(std::io::ErrorKind::InvalidData, "offset overflow"))?;
        self.offset = self.offset.checked_add(len).ok_or_else(|| {
            std::io::Error::new(std::io::ErrorKind::InvalidData, "offset overflow")
        })?;
        Ok(written)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.inner.flush()
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    fn tracks_written_offsets_accurately() {
        let mut writer = CountingWriter::new(Vec::new());
        assert_eq!(writer.offset(), 0);

        writer.write_bytes(b"%PDF-1.7\n").unwrap();
        assert_eq!(writer.offset(), 9);

        writer.write_byte(b'%').unwrap();
        assert_eq!(writer.offset(), 10);

        assert_eq!(writer.into_inner(), b"%PDF-1.7\n%");
    }

    #[test]
    fn detects_offset_overflow() {
        let mut writer = CountingWriter::with_offset(Vec::new(), u64::MAX - 2);
        let err = writer.write_bytes(b"abc").unwrap_err();
        assert!(matches!(err, WriteError::OffsetOverflow));
        assert_eq!(writer.offset(), u64::MAX - 2);
        assert!(writer.get_ref().is_empty());
    }
}
