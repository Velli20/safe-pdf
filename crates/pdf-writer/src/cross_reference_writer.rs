//! Cross-reference tables and streams.

use std::{collections::BTreeMap, io::Write};

use pdf_filter::{encode::CompressionLevel, filter::Filter};
use pdf_object_reader::{
    dictionary::Dictionary, object_id::ObjectId, object_variant::ObjectVariant,
    stream::StreamObject,
};

use crate::{
    error::{WriteError, WriteResult},
    object_serializer::ObjectSerializer,
};

/// The largest offset the ten digits of a table row can hold.
const MAX_TABLE_OFFSET: usize = 9_999_999_999;

/// Where one object is.
#[derive(Debug, Clone, Copy)]
enum WrittenEntry {
    /// The object 0, which heads the list of free objects.
    FreeListHead,
    /// The object stands on its own.
    Direct {
        /// Its position in the file.
        byte_offset: usize,
        /// Its generation.
        generation: u16,
    },
    /// The object is packed into an object stream.
    Packed {
        /// The number of the object stream.
        stream: u32,
        /// The object's index within the stream.
        index: u32,
    },
}

/// The three fields of an entry of a cross-reference stream.
struct StreamRow {
    /// The type of entry.
    kind: u8,
    /// The offset, or the number of the object stream.
    location: u64,
    /// The generation, or the index within the object stream.
    detail: u64,
}

impl TryFrom<WrittenEntry> for StreamRow {
    type Error = WriteError;

    fn try_from(entry: WrittenEntry) -> WriteResult<Self> {
        Ok(match entry {
            WrittenEntry::FreeListHead => Self {
                kind: 0,
                location: 0,
                detail: u16::MAX.into(),
            },
            WrittenEntry::Direct {
                byte_offset,
                generation,
            } => Self {
                kind: 1,
                location: u64::try_from(byte_offset).map_err(|_| WriteError::FileTooLarge)?,
                detail: generation.into(),
            },
            WrittenEntry::Packed { stream, index } => Self {
                kind: 2,
                location: stream.into(),
                detail: index.into(),
            },
        })
    }
}

/// The number of bytes a column of a cross-reference stream takes.
#[derive(Clone, Copy)]
struct ColumnWidth(u8);

impl ColumnWidth {
    /// The narrowest width that holds each of `values`.
    fn fitting(values: impl Iterator<Item = u64>) -> Self {
        let largest = values.max().unwrap_or_default();
        let width = (1..8)
            .find(|width| largest >> (8 * u32::from(*width)) == 0)
            .unwrap_or(8);
        Self(width)
    }

    /// Appends `value` to `data`, the most significant byte first.
    fn write(self, value: u64, data: &mut Vec<u8>) {
        let omitted = 8_usize.saturating_sub(self.0.into());
        data.extend(value.to_be_bytes().iter().skip(omitted));
    }
}

/// A run of consecutive object numbers.
struct Subsection<'a> {
    /// The first object number.
    first: u32,
    /// The entries, numbered from `first`.
    entries: Vec<&'a WrittenEntry>,
}

/// Collects where each object was written and writes the section that locates them.
#[derive(Debug, Default)]
pub struct CrossReferenceWriter {
    /// The entries of this section by object number.
    entries: BTreeMap<u32, WrittenEntry>,
}

impl CrossReferenceWriter {
    /// Creates the writer of a file's first section, which also lists the object 0. Sections
    /// of later revisions start from [`Self::default`].
    #[must_use]
    pub fn for_complete_file() -> Self {
        Self {
            entries: BTreeMap::from([(0, WrittenEntry::FreeListHead)]),
        }
    }

    /// Records an object written at `byte_offset`.
    pub fn record(&mut self, id: ObjectId, byte_offset: usize) {
        self.entries.insert(
            id.number,
            WrittenEntry::Direct {
                byte_offset,
                generation: id.generation,
            },
        );
    }

    /// Records an object packed into the object stream `stream` at `index`.
    pub fn record_compressed(&mut self, id: ObjectId, stream: ObjectId, index: u32) {
        self.entries.insert(
            id.number,
            WrittenEntry::Packed {
                stream: stream.number,
                index,
            },
        );
    }

    /// The section as a table, with `trailer` and `startxref`, to be written at `byte_offset`
    /// in the file.
    ///
    /// # Errors
    /// Fails when `trailer` cannot be written, or an object is out of a table's reach: too far
    /// into the file, or in an object stream.
    pub fn finish_table(self, trailer: &Dictionary, byte_offset: usize) -> WriteResult<Vec<u8>> {
        let mut output = b"xref\n".to_vec();
        for subsection in self.subsections() {
            writeln!(output, "{} {}", subsection.first, subsection.entries.len())?;
            for entry in subsection.entries {
                match *entry {
                    WrittenEntry::FreeListHead => {
                        output.extend_from_slice(b"0000000000 65535 f\r\n")
                    }
                    WrittenEntry::Direct {
                        byte_offset,
                        generation,
                    } if byte_offset <= MAX_TABLE_OFFSET => {
                        write!(output, "{byte_offset:010} {generation:05} n\r\n")?;
                    }
                    WrittenEntry::Direct { .. } => return Err(WriteError::FileTooLarge),
                    WrittenEntry::Packed { stream, .. } => {
                        return Err(WriteError::PackedObjectInTable(stream));
                    }
                }
            }
        }
        output.extend_from_slice(b"trailer\n");
        ObjectSerializer::new(&mut output).write_dictionary(trailer)?;
        write!(output, "\nstartxref\n{byte_offset}\n%%EOF\n")?;
        Ok(output)
    }

    /// The section as a cross-reference stream stored as the object `id`, with `startxref`, to
    /// be written at `byte_offset` in the file. The stream's dictionary extends `trailer`.
    ///
    /// The stream lists itself, and is never encrypted.
    ///
    /// # Errors
    /// Fails when the stream cannot be compressed or `trailer` cannot be written.
    pub fn finish_stream(
        mut self,
        id: ObjectId,
        mut trailer: Dictionary,
        byte_offset: usize,
        level: CompressionLevel,
    ) -> WriteResult<Vec<u8>> {
        self.record(id, byte_offset);
        let rows = self
            .entries
            .values()
            .map(|entry| StreamRow::try_from(*entry))
            .collect::<WriteResult<Vec<_>>>()?;
        let location_width = ColumnWidth::fitting(rows.iter().map(|row| row.location));
        let detail_width = ColumnWidth::fitting(rows.iter().map(|row| row.detail));
        let mut data = Vec::new();
        for row in &rows {
            data.push(row.kind);
            location_width.write(row.location, &mut data);
            detail_width.write(row.detail, &mut data);
        }

        let widths = [1, location_width.0, detail_width.0];
        trailer.insert(b"Type", ObjectVariant::name_from_bytes(b"XRef"));
        trailer.insert(
            b"W",
            ObjectVariant::Array(
                widths
                    .into_iter()
                    .map(|width| ObjectVariant::Integer(width.into()))
                    .collect(),
            ),
        );
        trailer.insert(b"Index", self.index()?);
        trailer.insert(b"Filter", ObjectVariant::name_from_bytes(b"FlateDecode"));
        let stream = StreamObject::new_encoded(
            id.number,
            id.generation,
            trailer,
            Filter::FlateDecode.encode(&data, level)?,
        );

        let mut output = Vec::new();
        ObjectSerializer::new(&mut output)
            .write_indirect_object(id, &ObjectVariant::Stream(stream))?;
        write!(output, "startxref\n{byte_offset}\n%%EOF\n")?;
        Ok(output)
    }

    /// The `/Index` array: the first number and length of each subsection.
    fn index(&self) -> WriteResult<ObjectVariant> {
        let mut values = Vec::new();
        for subsection in self.subsections() {
            let count =
                i64::try_from(subsection.entries.len()).map_err(|_| WriteError::TooManyObjects)?;
            values.push(ObjectVariant::Integer(subsection.first.into()));
            values.push(ObjectVariant::Integer(count));
        }
        Ok(ObjectVariant::Array(values.into()))
    }

    /// The entries divided into runs of consecutive object numbers.
    fn subsections(&self) -> Vec<Subsection<'_>> {
        let mut subsections: Vec<Subsection<'_>> = Vec::new();
        let mut expected = None;
        for (&number, entry) in &self.entries {
            match subsections.last_mut() {
                Some(current) if expected == Some(number) => current.entries.push(entry),
                _ => subsections.push(Subsection {
                    first: number,
                    entries: vec![entry],
                }),
            }
            expected = number.checked_add(1);
        }
        subsections
    }
}
