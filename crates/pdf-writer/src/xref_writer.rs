//! Cross-reference table (PDF 1.0+) and cross-reference stream (PDF 1.5+) writers.

use std::collections::BTreeMap;
use std::io::Write;

use pdf_object_reader::{
    dictionary::Dictionary, object_id::ObjectId, object_variant::ObjectVariant,
    pdf_array::PdfArray, stream::StreamObject,
};

use crate::counting_writer::CountingWriter;
use crate::error::WriteError;
use crate::object_serializer::{StreamEncodeOptions, write_dictionary, write_indirect_object};

/// Maximum byte offset representable in a classic 10-digit ASCII xref table row.
const MAX_CLASSIC_XREF_OFFSET: u64 = 9_999_999_999;

/// Selects the cross-reference format written at the end of a PDF file or update.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum XrefMode {
    /// Classic ASCII `xref` table followed by a `trailer` dictionary (PDF 1.0+).
    #[default]
    Table,
    /// Binary `/Type /XRef` cross-reference stream (PDF 1.5+).
    Stream,
}

/// A single cross-reference entry recorded by the writer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum XrefEntry {
    /// A free (unused) object entry (type 0).
    Free {
        /// Object number of the next free object in the free list.
        next_free: u32,
        /// Generation number to use if this object number is reused.
        generation: u16,
    },
    /// An in-use uncompressed indirect object at a byte offset (type 1).
    InUse {
        /// Byte offset from the beginning of the PDF file.
        offset: u64,
        /// Generation number of the object.
        generation: u16,
    },
    /// An in-use object stored inside an object stream (type 2, xref streams only).
    Compressed {
        /// Object number of the containing object stream.
        object_stream_number: u32,
        /// Zero-based index of the object within the object stream.
        index: u16,
    },
}

/// Writes a classic ASCII cross-reference table, `trailer` dictionary, `startxref`,
/// and `%%EOF` marker, returning the byte offset of the `xref` keyword.
///
/// When `include_free_head` is `true` (full document write), entry `0`
/// (`0000000000 65535 f \n`) is added if not already present in `entries`.
pub fn write_xref_table<W: Write>(
    writer: &mut CountingWriter<W>,
    entries: &BTreeMap<u32, XrefEntry>,
    trailer: &Dictionary,
    include_free_head: bool,
) -> Result<u64, WriteError> {
    let xref_offset = writer.offset();
    let mut table_entries = entries.clone();
    if include_free_head {
        table_entries.entry(0).or_insert(XrefEntry::Free {
            next_free: 0,
            generation: 65535,
        });
    }

    let subsections = group_subsections(&table_entries);
    writer.write_bytes(b"xref\n")?;

    for (first, group) in subsections {
        let header = format!("{first} {}\n", group.len());
        writer.write_bytes(header.as_bytes())?;
        for entry in group {
            match entry {
                XrefEntry::Free {
                    next_free,
                    generation,
                } => {
                    let row = format!("{next_free:010} {generation:05} f \n");
                    writer.write_bytes(row.as_bytes())?;
                }
                XrefEntry::InUse { offset, generation } => {
                    if offset > MAX_CLASSIC_XREF_OFFSET {
                        return Err(WriteError::ValueOverflow(
                            "classic xref offset exceeds 10 decimal digits",
                        ));
                    }
                    let row = format!("{offset:010} {generation:05} n \n");
                    writer.write_bytes(row.as_bytes())?;
                }
                XrefEntry::Compressed { .. } => {
                    return Err(WriteError::InvalidStreamState(
                        "compressed xref entries require XrefMode::Stream".to_owned(),
                    ));
                }
            }
        }
    }

    writer.write_bytes(b"trailer\n")?;
    write_dictionary(writer, trailer, StreamEncodeOptions::default())?;
    let footer = format!("\nstartxref\n{xref_offset}\n%%EOF\n");
    writer.write_bytes(footer.as_bytes())?;
    Ok(xref_offset)
}

/// Writes a PDF 1.5+ `/Type /XRef` cross-reference stream indirect object, `startxref`,
/// and `%%EOF` marker, returning the byte offset of the cross-reference stream object.
///
/// The cross-reference stream's own indirect entry (`xref_id`) is automatically added to
/// the written entries. When `include_free_head` is `true` (full document write), entry
/// `0` is added if not already present.
pub fn write_xref_stream<W: Write>(
    writer: &mut CountingWriter<W>,
    xref_id: ObjectId,
    entries: &BTreeMap<u32, XrefEntry>,
    mut trailer: Dictionary,
    include_free_head: bool,
    stream_opts: StreamEncodeOptions,
) -> Result<u64, WriteError> {
    if xref_id.number == 0 {
        return Err(WriteError::InvalidObjectId(0));
    }

    let xref_offset = writer.offset();
    let mut stream_entries = entries.clone();
    if include_free_head {
        stream_entries.entry(0).or_insert(XrefEntry::Free {
            next_free: 0,
            generation: 65535,
        });
    }
    stream_entries.insert(
        xref_id.number,
        XrefEntry::InUse {
            offset: xref_offset,
            generation: xref_id.generation,
        },
    );

    let (w1, w2, w3) = compute_field_widths(&stream_entries);
    let subsections = group_subsections(&stream_entries);

    let entry_width = usize::from(w1)
        .checked_add(usize::from(w2))
        .and_then(|n| n.checked_add(usize::from(w3)))
        .ok_or(WriteError::ValueOverflow(
            "xref stream entry width overflow",
        ))?;
    let total_entries: usize = subsections.iter().map(|(_, group)| group.len()).sum();
    let mut raw_data = Vec::with_capacity(total_entries.saturating_mul(entry_width));

    let mut index_values = Vec::with_capacity(subsections.len().saturating_mul(2));
    for (first, group) in subsections {
        let count = i64::try_from(group.len())
            .map_err(|_| WriteError::ValueOverflow("xref subsection count exceeds i64::MAX"))?;
        index_values.push(ObjectVariant::Integer(i64::from(first)));
        index_values.push(ObjectVariant::Integer(count));

        for entry in group {
            let (field1, field2, field3) = encode_entry_fields(entry);
            push_be_bytes(&mut raw_data, field1, w1);
            push_be_bytes(&mut raw_data, field2, w2);
            push_be_bytes(&mut raw_data, field3, w3);
        }
    }

    trailer.insert(b"Type", ObjectVariant::name_from_bytes(b"XRef"));
    trailer.insert(
        b"W",
        ObjectVariant::Array(PdfArray::new(vec![
            ObjectVariant::Integer(i64::from(w1)),
            ObjectVariant::Integer(i64::from(w2)),
            ObjectVariant::Integer(i64::from(w3)),
        ])),
    );
    trailer.insert(b"Index", ObjectVariant::Array(PdfArray::new(index_values)));

    let stream = StreamObject::new(xref_id.number, xref_id.generation, trailer, raw_data);
    write_indirect_object(writer, xref_id, &ObjectVariant::Stream(stream), stream_opts)?;

    let footer = format!("startxref\n{xref_offset}\n%%EOF\n");
    writer.write_bytes(footer.as_bytes())?;
    Ok(xref_offset)
}

/// Splits sorted object entries into contiguous `(first_object_number, entries)` runs.
fn group_subsections(entries: &BTreeMap<u32, XrefEntry>) -> Vec<(u32, Vec<XrefEntry>)> {
    let mut subsections: Vec<(u32, Vec<XrefEntry>)> = Vec::new();
    let mut expected_next: Option<u32> = None;

    for (&obj_num, &entry) in entries {
        if expected_next == Some(obj_num)
            && let Some((_, current_group)) = subsections.last_mut()
        {
            current_group.push(entry);
        } else {
            subsections.push((obj_num, vec![entry]));
        }
        expected_next = obj_num.checked_add(1);
    }

    subsections
}

/// Converts an [`XrefEntry`] into its three big-endian numeric fields `(type, f2, f3)`.
fn encode_entry_fields(entry: XrefEntry) -> (u64, u64, u64) {
    match entry {
        XrefEntry::Free {
            next_free,
            generation,
        } => (0, u64::from(next_free), u64::from(generation)),
        XrefEntry::InUse { offset, generation } => (1, offset, u64::from(generation)),
        XrefEntry::Compressed {
            object_stream_number,
            index,
        } => (2, u64::from(object_stream_number), u64::from(index)),
    }
}

/// Computes minimal `/W [w1 w2 w3]` field widths in bytes for `entries`.
fn compute_field_widths(entries: &BTreeMap<u32, XrefEntry>) -> (u8, u8, u8) {
    let mut max_f2: u64 = 0;
    let mut max_f3: u64 = 0;

    for &entry in entries.values() {
        let (_, f2, f3) = encode_entry_fields(entry);
        if f2 > max_f2 {
            max_f2 = f2;
        }
        if f3 > max_f3 {
            max_f3 = f3;
        }
    }

    let w1 = 1;
    let w2 = min_byte_width_at_least_one(max_f2);
    let w3 = min_byte_width_allow_zero(max_f3);
    (w1, w2, w3)
}

/// Returns the smallest byte count in `1..=8` that can represent `value`.
const fn min_byte_width_at_least_one(value: u64) -> u8 {
    let width = min_byte_width_allow_zero(value);
    if width == 0 { 1 } else { width }
}

/// Returns the smallest byte count in `0..=8` that can represent `value`.
const fn min_byte_width_allow_zero(value: u64) -> u8 {
    if value == 0 {
        return 0;
    }
    let used_bits = 64_u32.saturating_sub(value.leading_zeros());
    let bytes = used_bits.saturating_add(7) / 8;
    // `used_bits` is in 1..=64, so `bytes` is in 1..=8.
    match bytes {
        1 => 1,
        2 => 2,
        3 => 3,
        4 => 4,
        5 => 5,
        6 => 6,
        7 => 7,
        _ => 8,
    }
}

/// Appends the lowest `width` bytes of `value` in big-endian order.
fn push_be_bytes(out: &mut Vec<u8>, value: u64, width: u8) {
    let be = value.to_be_bytes();
    let start = usize::from(8_u8.saturating_sub(width));
    if let Some(slice) = be.get(start..) {
        out.extend_from_slice(slice);
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    fn groups_contiguous_and_disjoint_subsections() {
        let mut entries = BTreeMap::new();
        entries.insert(
            0,
            XrefEntry::Free {
                next_free: 0,
                generation: 65535,
            },
        );
        entries.insert(
            1,
            XrefEntry::InUse {
                offset: 15,
                generation: 0,
            },
        );
        entries.insert(
            2,
            XrefEntry::InUse {
                offset: 50,
                generation: 0,
            },
        );
        entries.insert(
            5,
            XrefEntry::InUse {
                offset: 120,
                generation: 1,
            },
        );

        let groups = group_subsections(&entries);
        assert_eq!(groups.len(), 2);
        assert_eq!(
            groups.first().map(|(first, g)| (*first, g.len())),
            Some((0, 3))
        );
        assert_eq!(
            groups.get(1).map(|(first, g)| (*first, g.len())),
            Some((5, 1))
        );
    }

    #[test]
    fn classic_xref_table_formats_exact_20_byte_rows() {
        let mut entries = BTreeMap::new();
        entries.insert(
            1,
            XrefEntry::InUse {
                offset: 15,
                generation: 0,
            },
        );
        entries.insert(
            4,
            XrefEntry::InUse {
                offset: 256,
                generation: 2,
            },
        );

        let mut trailer = Dictionary::default();
        trailer.insert(b"Size", ObjectVariant::Integer(5));

        let mut writer = CountingWriter::with_offset(Vec::new(), 512);
        let offset = write_xref_table(&mut writer, &entries, &trailer, true).unwrap();
        assert_eq!(offset, 512);

        let output = String::from_utf8(writer.into_inner()).unwrap();
        let expected = concat!(
            "xref\n",
            "0 2\n",
            "0000000000 65535 f \n",
            "0000000015 00000 n \n",
            "4 1\n",
            "0000000256 00002 n \n",
            "trailer\n",
            "<</Size 5>>\n",
            "startxref\n",
            "512\n",
            "%%EOF\n",
        );
        assert_eq!(output, expected);
    }

    #[test]
    fn computes_minimal_field_widths() {
        assert_eq!(min_byte_width_allow_zero(0), 0);
        assert_eq!(min_byte_width_at_least_one(0), 1);
        assert_eq!(min_byte_width_at_least_one(0xFF), 1);
        assert_eq!(min_byte_width_at_least_one(0x100), 2);
        assert_eq!(min_byte_width_at_least_one(0xFF_FFFF), 3);
        assert_eq!(min_byte_width_at_least_one(0x100_0000), 4);
        assert_eq!(min_byte_width_at_least_one(u64::MAX), 8);
    }
}
