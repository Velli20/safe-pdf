//! Cross-reference tables and streams.

use std::{collections::BTreeMap, io::Write};

use pdf_object_reader::{
    dictionary::Dictionary, object_id::ObjectId, object_variant::ObjectVariant,
    stream::StreamObject,
};
use pdf_object_writer::ObjectSerializer;

use crate::error::{WriteError, WriteResult};

/// The largest offset the ten digits of a table row can hold.
const MAX_TABLE_OFFSET: u64 = 9_999_999_999;

/// Where one object is.
#[derive(Debug, Clone, Copy)]
enum WrittenEntry {
    /// No object has the number: the object 0, which heads the list of free objects, or a number
    /// that was allocated but never used.
    Free,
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
            WrittenEntry::Free => Self {
                kind: 0,
                location: 0,
                detail: u16::MAX.into(),
            },
            WrittenEntry::Direct {
                byte_offset,
                generation,
            } => Self {
                kind: 1,
                location: byte_offset.try_into()?,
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
pub(crate) struct CrossReferenceWriter {
    /// The entries of this section by object number.
    entries: BTreeMap<u32, WrittenEntry>,
}

impl CrossReferenceWriter {
    /// Creates the writer of a file's first section, which also lists the object 0. Sections
    /// of later revisions start from [`Self::default`].
    #[must_use]
    pub(crate) fn for_complete_file() -> Self {
        Self {
            entries: BTreeMap::from([(0, WrittenEntry::Free)]),
        }
    }

    /// Records an object written at `byte_offset`.
    pub(crate) fn record(&mut self, id: ObjectId, byte_offset: usize) {
        self.entries.insert(
            id.number,
            WrittenEntry::Direct {
                byte_offset,
                generation: id.generation,
            },
        );
    }

    /// Records an object packed into the object stream `stream` at `index`.
    pub(crate) fn record_compressed(&mut self, id: ObjectId, stream: ObjectId, index: u32) {
        self.entries.insert(
            id.number,
            WrittenEntry::Packed {
                stream: stream.number,
                index,
            },
        );
    }

    /// Lists the numbers up to `highest_number` that no object has as free, since the only section
    /// of a complete file has to be without gaps. The section of an update stays as it is.
    pub(crate) fn fill_gaps(&mut self, highest_number: u32) {
        if !self.entries.contains_key(&0) {
            return;
        }
        for number in 0..=highest_number {
            self.entries.entry(number).or_insert(WrittenEntry::Free);
        }
    }

    /// Appends the section as a table, followed by `trailer`, to `output`.
    ///
    /// # Errors
    /// Fails when `trailer` cannot be written, or an object is out of a table's reach: too far
    /// into the file, or in an object stream.
    pub(crate) fn write_table(
        &self,
        trailer: &Dictionary,
        output: &mut Vec<u8>,
    ) -> WriteResult<()> {
        output.extend_from_slice(b"xref\n");
        for subsection in self.subsections() {
            writeln!(output, "{} {}", subsection.first, subsection.entries.len())?;
            for entry in subsection.entries {
                match *entry {
                    WrittenEntry::Free => output.extend_from_slice(b"0000000000 65535 f\r\n"),
                    WrittenEntry::Direct {
                        byte_offset,
                        generation,
                    } if u64::try_from(byte_offset)
                        .is_ok_and(|offset| offset <= MAX_TABLE_OFFSET) =>
                    {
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
        ObjectSerializer::new(output).write_dictionary(trailer)?;
        output.push(b'\n');
        Ok(())
    }

    /// Builds the section as a cross-reference stream to be stored as the object `id` at
    /// `byte_offset`, not compressed yet. The stream lists itself, and its dictionary extends
    /// `trailer`.
    ///
    /// The stream is never encrypted.
    ///
    /// # Errors
    /// Fails when an object is too far into the file.
    pub(crate) fn build_stream(
        &mut self,
        id: ObjectId,
        byte_offset: usize,
        mut trailer: Dictionary,
    ) -> WriteResult<StreamObject> {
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
        Ok(StreamObject::new(id.number, id.generation, trailer, data))
    }

    /// The `/Index` array: the first number and length of each subsection.
    fn index(&self) -> WriteResult<ObjectVariant> {
        let mut values = Vec::new();
        for subsection in self.subsections() {
            values.push(ObjectVariant::Integer(subsection.first.into()));
            values.push(ObjectVariant::Integer(subsection.entries.len().try_into()?));
        }
        Ok(ObjectVariant::Array(values.into()))
    }

    /// The entries divided into runs of consecutive object numbers.
    fn subsections(&self) -> Vec<Subsection<'_>> {
        let entries: Vec<_> = self.entries.iter().collect();
        entries
            .chunk_by(|(number, _), (next, _)| number.checked_add(1) == Some(**next))
            .filter_map(|run| {
                let (first, _) = run.first()?;
                Some(Subsection {
                    first: **first,
                    entries: run.iter().map(|(_, entry)| *entry).collect(),
                })
            })
            .collect()
    }
}
