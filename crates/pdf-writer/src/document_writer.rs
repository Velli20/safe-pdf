//! Low-level PDF document writer coordinating header, indirect objects, and xref sections.

use std::collections::BTreeMap;
use std::io::Write;

use bytes::Bytes;
use pdf_filter::encode::CompressionLevel;
use pdf_object_reader::{
    dictionary::Dictionary, object_id::ObjectId, object_variant::ObjectVariant,
    stream::StreamObject, version::Version,
};

use crate::counting_writer::CountingWriter;
use crate::error::WriteError;
use crate::object_serializer::{StreamEncodeOptions, write_indirect_object};
use crate::xref_writer::{XrefEntry, XrefMode, write_xref_stream, write_xref_table};

/// Binary comment bytes emitted right after `%PDF-X.Y\n` (ISO 32000-1 §7.5.2).
const BINARY_HEADER_COMMENT: &[u8] = b"%\xE2\xE3\xCF\xD3\n";

/// Configuration options for [`PdfWriter`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WriterOptions {
    /// PDF specification version emitted in the file header.
    pub version: Version,
    /// Cross-reference section format (classic table vs. PDF 1.5+ stream).
    pub xref_mode: XrefMode,
    /// Whether decoded streams are compressed with `FlateDecode`.
    pub compress_streams: bool,
    /// Zlib compression effort used when `compress_streams` is enabled.
    pub compression_level: CompressionLevel,
}

impl Default for WriterOptions {
    fn default() -> Self {
        Self {
            version: Version::new(1, 7),
            xref_mode: XrefMode::Table,
            compress_streams: true,
            compression_level: CompressionLevel::Default,
        }
    }
}

/// Low-level writer that emits a complete PDF file or incremental update to any [`Write`] sink.
#[derive(Debug)]
pub struct PdfWriter<W> {
    writer: CountingWriter<W>,
    options: WriterOptions,
    next_object_number: u32,
    entries: BTreeMap<u32, XrefEntry>,
    prev_xref_offset: Option<u64>,
    is_incremental: bool,
}

impl<W: Write> PdfWriter<W> {
    /// Starts a new PDF document, immediately writing the `%PDF-X.Y` header and
    /// four-byte binary comment.
    pub fn new(writer: W, options: WriterOptions) -> Result<Self, WriteError> {
        let mut counting = CountingWriter::new(writer);
        let header = format!(
            "%PDF-{}.{}\n",
            options.version.major(),
            options.version.minor()
        );
        counting.write_bytes(header.as_bytes())?;
        counting.write_bytes(BINARY_HEADER_COMMENT)?;

        Ok(Self {
            writer: counting,
            options,
            next_object_number: 1,
            entries: BTreeMap::new(),
            prev_xref_offset: None,
            is_incremental: false,
        })
    }

    /// Starts an incremental update appended to an existing PDF of length `base_len`.
    ///
    /// No file header is written; new objects begin at byte offset `base_len`, object
    /// allocation starts at `next_object_number`, and `/Prev` is set to `prev_xref_offset`
    /// when [`Self::finish`] writes the trailer.
    pub fn new_incremental(
        writer: W,
        base_len: u64,
        next_object_number: u32,
        prev_xref_offset: u64,
        options: WriterOptions,
    ) -> Result<Self, WriteError> {
        if next_object_number == 0 {
            return Err(WriteError::InvalidObjectId(0));
        }

        Ok(Self {
            writer: CountingWriter::with_offset(writer, base_len),
            options,
            next_object_number,
            entries: BTreeMap::new(),
            prev_xref_offset: Some(prev_xref_offset),
            is_incremental: true,
        })
    }

    /// Returns the current byte offset in the output PDF.
    pub fn offset(&self) -> u64 {
        self.writer.offset()
    }

    /// Allocates the next unused indirect [`ObjectId`] (generation `0`), starting at `1`.
    pub fn alloc_id(&mut self) -> Result<ObjectId, WriteError> {
        let number = self.next_object_number;
        self.next_object_number = number
            .checked_add(1)
            .ok_or(WriteError::InvalidObjectId(number))?;
        Ok(ObjectId::new(number, 0))
    }

    /// Writes an indirect object and records its exact byte offset in the xref table.
    ///
    /// Returns the byte offset where the indirect object header was written.
    pub fn write_object(
        &mut self,
        id: ObjectId,
        object: &ObjectVariant,
    ) -> Result<u64, WriteError> {
        if id.number == 0 {
            return Err(WriteError::InvalidObjectId(0));
        }
        let offset = self.writer.offset();
        let stream_opts = self.stream_encode_options();
        write_indirect_object(&mut self.writer, id, object, stream_opts)?;
        self.entries.insert(
            id.number,
            XrefEntry::InUse {
                offset,
                generation: id.generation,
            },
        );
        if id.number >= self.next_object_number {
            self.next_object_number = id
                .number
                .checked_add(1)
                .ok_or(WriteError::InvalidObjectId(id.number))?;
        }
        Ok(offset)
    }

    /// Convenience wrapper that creates a decoded [`StreamObject`] from `dictionary` and
    /// `data` and writes it as indirect object `id`.
    ///
    /// Returns the byte offset where the indirect stream object was written.
    pub fn write_stream(
        &mut self,
        id: ObjectId,
        dictionary: Dictionary,
        data: &[u8],
    ) -> Result<u64, WriteError> {
        let stream = StreamObject::new(
            id.number,
            id.generation,
            dictionary,
            Bytes::copy_from_slice(data),
        );
        self.write_object(id, &ObjectVariant::Stream(stream))
    }

    /// Records a free entry in the cross-reference section (e.g. for deleting an object
    /// in an incremental update).
    pub fn record_free_entry(
        &mut self,
        object_number: u32,
        next_free: u32,
        generation: u16,
    ) -> Result<(), WriteError> {
        self.entries.insert(
            object_number,
            XrefEntry::Free {
                next_free,
                generation,
            },
        );
        if object_number >= self.next_object_number {
            self.next_object_number = object_number
                .checked_add(1)
                .ok_or(WriteError::InvalidObjectId(object_number))?;
        }
        Ok(())
    }

    /// Finalizes the PDF by writing the cross-reference section, trailer (with `/Size`
    /// and optional `/Prev`), `startxref`, and `%%EOF`, returning the underlying writer.
    pub fn finish(mut self, mut trailer: Dictionary) -> Result<W, WriteError> {
        if let Some(prev) = self.prev_xref_offset {
            let prev_i64 = i64::try_from(prev)
                .map_err(|_| WriteError::ValueOverflow("Prev xref offset exceeds i64::MAX"))?;
            trailer.insert(b"Prev", ObjectVariant::Integer(prev_i64));
        }

        let include_free_head = !self.is_incremental;
        let stream_opts = self.stream_encode_options();

        match self.options.xref_mode {
            XrefMode::Table => {
                let size = self.compute_size(None)?;
                trailer.insert(b"Size", ObjectVariant::Integer(i64::from(size)));
                write_xref_table(&mut self.writer, &self.entries, &trailer, include_free_head)?;
            }
            XrefMode::Stream => {
                let xref_id = self.alloc_id()?;
                let size = self.compute_size(Some(xref_id.number))?;
                trailer.insert(b"Size", ObjectVariant::Integer(i64::from(size)));
                write_xref_stream(
                    &mut self.writer,
                    xref_id,
                    &self.entries,
                    trailer,
                    include_free_head,
                    stream_opts,
                )?;
            }
        }

        self.writer.flush()?;
        Ok(self.writer.into_inner())
    }

    fn stream_encode_options(&self) -> StreamEncodeOptions {
        StreamEncodeOptions {
            compress: self.options.compress_streams,
            compression_level: self.options.compression_level,
            only_if_smaller: true,
        }
    }

    fn compute_size(&self, extra_object_number: Option<u32>) -> Result<u32, WriteError> {
        let mut size = self.next_object_number.max(1);
        if let Some(&max_key) = self.entries.keys().next_back() {
            let needed = max_key
                .checked_add(1)
                .ok_or(WriteError::InvalidObjectId(max_key))?;
            if needed > size {
                size = needed;
            }
        }
        if let Some(extra) = extra_object_number {
            let needed = extra
                .checked_add(1)
                .ok_or(WriteError::InvalidObjectId(extra))?;
            if needed > size {
                size = needed;
            }
        }
        Ok(size)
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    use pdf_document::reader::PdfReader;
    use pdf_object_reader::pdf_array::PdfArray;

    fn build_minimal_one_page_pdf(options: WriterOptions) -> Vec<u8> {
        let mut writer = PdfWriter::new(Vec::new(), options).unwrap();

        let catalog_id = writer.alloc_id().unwrap();
        let pages_id = writer.alloc_id().unwrap();
        let page_id = writer.alloc_id().unwrap();
        let content_id = writer.alloc_id().unwrap();

        let catalog = Dictionary::from_entries([
            (
                b"Type".as_slice(),
                ObjectVariant::name_from_bytes(b"Catalog"),
            ),
            (b"Pages".as_slice(), ObjectVariant::Reference(pages_id)),
        ]);
        writer
            .write_object(catalog_id, &ObjectVariant::Dictionary(catalog))
            .unwrap();

        let pages = Dictionary::from_entries([
            (b"Type".as_slice(), ObjectVariant::name_from_bytes(b"Pages")),
            (
                b"Kids".as_slice(),
                ObjectVariant::Array(PdfArray::new(vec![ObjectVariant::Reference(page_id)])),
            ),
            (b"Count".as_slice(), ObjectVariant::Integer(1)),
        ]);
        writer
            .write_object(pages_id, &ObjectVariant::Dictionary(pages))
            .unwrap();

        let page = Dictionary::from_entries([
            (b"Type".as_slice(), ObjectVariant::name_from_bytes(b"Page")),
            (b"Parent".as_slice(), ObjectVariant::Reference(pages_id)),
            (
                b"MediaBox".as_slice(),
                ObjectVariant::Array(PdfArray::new(vec![
                    ObjectVariant::Integer(0),
                    ObjectVariant::Integer(0),
                    ObjectVariant::Integer(612),
                    ObjectVariant::Integer(792),
                ])),
            ),
            (b"Contents".as_slice(), ObjectVariant::Reference(content_id)),
        ]);
        writer
            .write_object(page_id, &ObjectVariant::Dictionary(page))
            .unwrap();

        let content_bytes = b"0 0 612 792 re f\n".repeat(16);
        writer
            .write_stream(content_id, Dictionary::default(), &content_bytes)
            .unwrap();

        let trailer =
            Dictionary::from_entries([(b"Root".as_slice(), ObjectVariant::Reference(catalog_id))]);
        writer.finish(trailer).unwrap()
    }

    #[test]
    fn round_trips_minimal_pdf_with_classic_xref_table() {
        let options = WriterOptions {
            version: Version::new(1, 7),
            xref_mode: XrefMode::Table,
            compress_streams: true,
            compression_level: CompressionLevel::Default,
        };
        let bytes = build_minimal_one_page_pdf(options);

        let document = PdfReader.read_from_bytes(bytes, None).unwrap();
        assert_eq!(document.page_count(), 1);
        assert_eq!(document.version(), Version::new(1, 7));
    }

    #[test]
    fn round_trips_minimal_pdf_with_xref_stream() {
        let options = WriterOptions {
            version: Version::new(1, 5),
            xref_mode: XrefMode::Stream,
            compress_streams: true,
            compression_level: CompressionLevel::Default,
        };
        let bytes = build_minimal_one_page_pdf(options);

        let document = PdfReader.read_from_bytes(bytes, None).unwrap();
        assert_eq!(document.page_count(), 1);
        assert_eq!(document.version(), Version::new(1, 5));
    }

    #[test]
    fn round_trips_incremental_update_adding_info_dictionary() {
        let options = WriterOptions {
            version: Version::new(1, 7),
            xref_mode: XrefMode::Table,
            compress_streams: false,
            compression_level: CompressionLevel::Default,
        };
        let mut base = build_minimal_one_page_pdf(options);

        // Locate the base PDF's `startxref` offset.
        let marker = b"startxref\n";
        let pos = base
            .windows(marker.len())
            .rposition(|w| w == marker)
            .unwrap()
            + marker.len();
        let end = base
            .get(pos..)
            .unwrap()
            .iter()
            .position(|&b| b == b'\n')
            .unwrap()
            + pos;
        let prev_xref_offset: u64 = std::str::from_utf8(base.get(pos..end).unwrap())
            .unwrap()
            .parse()
            .unwrap();

        let base_len = u64::try_from(base.len()).unwrap();
        let mut inc =
            PdfWriter::new_incremental(&mut base, base_len, 5, prev_xref_offset, options).unwrap();
        let info_id = inc.alloc_id().unwrap();
        assert_eq!(info_id, ObjectId::new(5, 0));

        let info = Dictionary::from_entries([(
            b"Title".as_slice(),
            pdf_object_reader::pdf_string::PdfString::from(
                b"Updated PDF",
                pdf_object_reader::string_kind::StringKind::Literal,
            ),
        )]);
        inc.write_object(info_id, &ObjectVariant::Dictionary(info))
            .unwrap();

        let trailer = Dictionary::from_entries([
            (
                b"Root".as_slice(),
                ObjectVariant::Reference(ObjectId::new(1, 0)),
            ),
            (b"Info".as_slice(), ObjectVariant::Reference(info_id)),
        ]);
        inc.finish(trailer).unwrap();

        let document = PdfReader.read_from_bytes(base, None).unwrap();
        assert_eq!(document.page_count(), 1);
        assert_eq!(document.info_id(), Some(ObjectId::new(5, 0)));
        assert!(document.info().is_some());
    }
}
