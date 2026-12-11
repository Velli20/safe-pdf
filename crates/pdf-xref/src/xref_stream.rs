use std::collections::BTreeMap;

use pdf_filter::filter::DecodedStream;
use pdf_object_reader::{
    FromPdfObject, ObjectAccess, ObjectContext, ObjectReadError, ReadResult,
    cross_reference_table::CrossReferenceEntryType, pdf_name::PdfName, trailer::Trailer,
};

/// A cross-reference stream (PDF 1.5+) section: its decoded entries and its dictionary,
/// which serves as the section's trailer.
///
/// Cross-reference streams replace traditional xref tables in modern PDFs. They encode
/// the same information in a compact binary format stored as a stream object with
/// `/Type /XRef`.
pub(crate) struct XrefStreamSection {
    /// The decoded entries, or why the stream data could not be decoded.
    pub(crate) entries: ReadResult<BTreeMap<u32, CrossReferenceEntryType>>,
    /// The stream dictionary.
    pub(crate) trailer: Trailer,
}

/// The entries of a cross-reference stream, read from its filter-decoded data.
pub(crate) struct XrefStreamEntries(pub(crate) BTreeMap<u32, CrossReferenceEntryType>);

impl FromPdfObject for XrefStreamEntries {
    fn from_pdf_object(
        mut context: ObjectContext<'_, impl ObjectAccess + ?Sized>,
    ) -> ReadResult<Self> {
        let format: XrefStreamFormat = context.reborrow().decode()?;
        let DecodedStream(data) = context.decode()?;
        Ok(Self(format.entries(&data)))
    }
}

/// How a cross-reference stream lays out its entries: the `/W` field widths and the
/// `/Index` subsections that number them.
struct XrefStreamFormat {
    layout: XrefStreamLayout,
    index: XrefIndex,
}

/// Reads the stream dictionary's `/Type`, `/W` and `/Index`, defaulting `/Index` to
/// `[0 Size]`.
impl FromPdfObject for XrefStreamFormat {
    fn from_pdf_object(context: ObjectContext<'_, impl ObjectAccess + ?Sized>) -> ReadResult<Self> {
        let mut dictionary = context.dictionary()?;
        dictionary.optional::<XrefType>(b"Type")?;
        let layout = dictionary.required(b"W")?;
        let index = match dictionary.optional(b"Index")? {
            Some(index) => index,
            None => XrefIndex::whole(dictionary.required(b"Size")?),
        };
        Ok(Self { layout, index })
    }
}

impl XrefStreamFormat {
    /// Decodes and numbers the complete entries in the stream's decoded `data`.
    ///
    /// A truncated final entry is dropped, and an entry numbered past the largest object
    /// number names no object.
    fn entries(&self, data: &[u8]) -> BTreeMap<u32, CrossReferenceEntryType> {
        let width = self.layout.entry_width();
        // `/W [0 0 0]` declares no entries.
        if width == 0 {
            return BTreeMap::new();
        }
        self.index
            .numbers()
            .zip(data.chunks_exact(width))
            .filter_map(|(number, bytes)| Some((number?, self.layout.entry(bytes))))
            .collect()
    }
}

/// The `/Type` of a cross-reference stream, which must name `XRef`.
struct XrefType;

impl FromPdfObject for XrefType {
    fn from_pdf_object(context: ObjectContext<'_, impl ObjectAccess + ?Sized>) -> ReadResult<Self> {
        let name: PdfName = context.decode()?;
        if name.as_bytes() == b"XRef" {
            return Ok(Self);
        }
        Err(ObjectReadError::Decode {
            target: "cross-reference stream",
            source: format!(
                "expected /Type XRef, found {}",
                String::from_utf8_lossy(name.as_bytes())
            )
            .into(),
        })
    }
}

/// The `/Index` subsections that number a cross-reference stream's entries, in order.
struct XrefIndex(Vec<XrefSubsection>);

/// Reads `/Index` as `[first count first count ...]` pairs.
impl FromPdfObject for XrefIndex {
    fn from_pdf_object(context: ObjectContext<'_, impl ObjectAccess + ?Sized>) -> ReadResult<Self> {
        let values: Vec<u32> = context.decode()?;
        let (pairs, []) = values.as_chunks::<2>() else {
            return Err(ObjectReadError::Decode {
                target: "cross-reference stream",
                source: format!(
                    "expected an /Index array with an even number of elements, found {}",
                    values.len()
                )
                .into(),
            });
        };
        Ok(Self(
            pairs
                .iter()
                .map(|&[first, count]| XrefSubsection { first, count })
                .collect(),
        ))
    }
}

impl XrefIndex {
    /// Returns the single subsection `[0 size]` that `/Index` defaults to.
    fn whole(size: u32) -> Self {
        Self(vec![XrefSubsection {
            first: 0,
            count: size,
        }])
    }

    /// Returns the object number of each entry, in stream order.
    fn numbers(&self) -> impl Iterator<Item = Option<u32>> + '_ {
        self.0.iter().flat_map(XrefSubsection::numbers)
    }
}

/// One `/Index` subsection: `count` entries numbered from `first`.
struct XrefSubsection {
    first: u32,
    count: u32,
}

impl XrefSubsection {
    /// Returns the object number of each of the subsection's entries.
    ///
    /// An entry past the largest object number is `None`; it still occupies its place in
    /// the stream.
    fn numbers(&self) -> impl Iterator<Item = Option<u32>> + use<> {
        let first = self.first;
        (0..self.count).map(move |offset| first.checked_add(offset))
    }
}

/// The `/W` field widths of one cross-reference stream entry, in bytes.
#[derive(Clone, Copy)]
struct XrefStreamLayout {
    type_width: usize,
    second_width: usize,
    third_width: usize,
}

/// Reads the `/W` field widths.
impl FromPdfObject for XrefStreamLayout {
    fn from_pdf_object(context: ObjectContext<'_, impl ObjectAccess + ?Sized>) -> ReadResult<Self> {
        let [type_width, second_width, third_width] = context.array()?.read_array::<usize, 3>()?;
        Ok(Self {
            type_width,
            second_width,
            third_width,
        })
    }
}

impl XrefStreamLayout {
    /// Returns the width of one complete entry.
    fn entry_width(&self) -> usize {
        self.type_width
            .saturating_add(self.second_width)
            .saturating_add(self.third_width)
    }

    /// Decodes one entry; an entry that names no object is free.
    fn entry(&self, bytes: &[u8]) -> CrossReferenceEntryType {
        self.declared_entry(bytes)
            .unwrap_or(CrossReferenceEntryType::Free)
    }

    /// Decodes the object one entry declares; `None` when it names no object: type 0, an
    /// unknown type, or a field too large for its value.
    ///
    /// A missing type field means type 1.
    fn declared_entry(&self, bytes: &[u8]) -> Option<CrossReferenceEntryType> {
        let mut fields = EntryFields(bytes.iter());
        let entry_type: u8 = match self.type_width {
            0 => 1,
            width => fields.read(width)?,
        };
        match entry_type {
            1 => Some(CrossReferenceEntryType::Normal {
                byte_offset: fields.read(self.second_width)?,
                generation_number: fields.read(self.third_width)?,
            }),
            2 => Some(CrossReferenceEntryType::Compressed {
                object_stream_number: fields.read(self.second_width)?,
            }),
            _ => None,
        }
    }
}

/// The big-endian integer fields of one entry, read in order.
struct EntryFields<'data>(std::slice::Iter<'data, u8>);

impl EntryFields<'_> {
    /// Reads the next `width` bytes; `None` if the value does not fit in `T`.
    ///
    /// A missing field reads as zero.
    fn read<T: TryFrom<u64>>(&mut self, width: usize) -> Option<T> {
        let value = self
            .0
            .by_ref()
            .take(width)
            .try_fold(0_u64, |value, &byte| {
                value.checked_mul(256)?.checked_add(u64::from(byte))
            })?;
        T::try_from(value).ok()
    }
}

#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic,
    clippy::as_conversions,
    clippy::arithmetic_side_effects
)]
mod tests {
    use pdf_object_reader::{
        EmptySource, ObjectReader, cross_reference_table::CrossReferenceEntryType,
        dictionary::Dictionary, object_variant::ObjectVariant, stream::StreamObject,
    };
    use std::collections::BTreeMap;

    use super::*;

    fn parse_xref_stream(
        stream: StreamObject,
    ) -> ReadResult<BTreeMap<u32, CrossReferenceEntryType>> {
        let XrefStreamEntries(entries) =
            ObjectReader::new(EmptySource).read(&ObjectVariant::Stream(stream))?;
        Ok(entries)
    }

    /// Helper to build a minimal xref stream for testing.
    fn build_xref_stream(
        w: [usize; 3],
        index: Option<Vec<usize>>,
        size: usize,
        raw_data: Vec<u8>,
    ) -> StreamObject {
        let mut dict_map = BTreeMap::new();
        dict_map.insert(
            Vec::from(b"Type"),
            pdf_object_reader::pdf_string::PdfString::from(
                b"XRef",
                pdf_object_reader::string_kind::StringKind::Name,
            ),
        );
        dict_map.insert(Vec::from(b"Size"), ObjectVariant::Integer(size as i64));
        dict_map.insert(
            Vec::from(b"W"),
            ObjectVariant::Array(
                w.iter()
                    .map(|&v| ObjectVariant::Integer(v as i64))
                    .collect(),
            ),
        );
        if let Some(idx) = index {
            dict_map.insert(
                Vec::from(b"Index"),
                ObjectVariant::Array(
                    idx.iter()
                        .map(|&v| ObjectVariant::Integer(v as i64))
                        .collect(),
                ),
            );
        }
        dict_map.insert(
            Vec::from(b"Length"),
            ObjectVariant::Integer(raw_data.len() as i64),
        );

        StreamObject::new_encoded(0, 0, Dictionary::from_iter(dict_map), raw_data)
    }

    #[test]
    fn test_parse_xref_stream_all_types() {
        // W = [1 2 1]: 1 byte type, 2 bytes field2, 1 byte field3
        let mut data = Vec::new();
        // Entry 0: free
        data.extend_from_slice(&[0, 0, 0, 255]);
        // Entry 1: normal at offset 256
        data.extend_from_slice(&[1, 1, 0, 0]);
        // Entry 2: compressed in stream 5, index 0
        data.extend_from_slice(&[2, 0, 5, 0]);
        // Entry 3: normal at offset 512
        data.extend_from_slice(&[1, 2, 0, 0]);

        let stream = build_xref_stream([1, 2, 1], None, 4, data);
        let entries = parse_xref_stream(stream).unwrap();

        assert_eq!(entries.len(), 4);

        let e0 = &entries[&0];
        assert!(e0.is_free());

        let e1 = &entries[&1];
        assert_eq!(e1.byte_offset(), Some(256));

        let e2 = &entries[&2];
        assert_eq!(e2, &CrossReferenceEntryType::new_compressed(5));

        let e3 = &entries[&3];
        assert_eq!(e3.byte_offset(), Some(512));
    }

    #[test]
    fn test_parse_xref_stream_w1_zero_defaults_to_type_1() {
        // When w1=0, type defaults to 1 (normal)
        let mut data = Vec::new();
        data.extend_from_slice(&[0, 100]);
        data.extend_from_slice(&[0, 200]);

        let stream = build_xref_stream([0, 2, 0], None, 2, data);
        let entries = parse_xref_stream(stream).unwrap();

        assert_eq!(entries.len(), 2);
        assert_eq!(entries[&0].byte_offset(), Some(100));
        assert_eq!(entries[&1].byte_offset(), Some(200));
    }

    #[test]
    fn test_parse_xref_stream_with_index() {
        // /Index [5 2 10 1] — objects 5-6 and object 10
        let mut data = Vec::new();
        data.extend_from_slice(&[1, 50, 0]);
        data.extend_from_slice(&[1, 60, 0]);
        data.extend_from_slice(&[1, 100, 0]);

        let stream = build_xref_stream([1, 1, 1], Some(vec![5, 2, 10, 1]), 11, data);
        let entries = parse_xref_stream(stream).unwrap();

        assert_eq!(entries.len(), 3);
        assert_eq!(entries[&5].byte_offset(), Some(50));
        assert_eq!(entries[&6].byte_offset(), Some(60));
        assert_eq!(entries[&10].byte_offset(), Some(100));
        assert!(!entries.contains_key(&0));
        assert!(!entries.contains_key(&7));
    }

    #[test]
    fn test_parse_xref_stream_keeps_complete_entries_from_truncated_data() {
        let stream = build_xref_stream([1, 1, 1], None, 2, vec![1, 42, 0, 1, 84]);

        let entries = parse_xref_stream(stream).unwrap();

        assert_eq!(entries.len(), 1);
        assert_eq!(entries[&0].byte_offset(), Some(42));
    }

    #[test]
    fn test_parse_xref_stream_maps_unknown_entry_types_to_free_entries() {
        let stream = build_xref_stream([1, 1, 1], None, 1, vec![9, 42, 7]);

        let entries = parse_xref_stream(stream).unwrap();

        assert_eq!(entries[&0], CrossReferenceEntryType::Free);
    }

    /// Builds a compressed xref stream with FlateDecode + PNG Up predictor,
    /// mimicking what real PDFs like linearized documents produce.
    fn build_compressed_xref_stream(
        w: [usize; 3],
        index: Option<Vec<usize>>,
        size: usize,
        raw_entries: Vec<u8>,
        columns: usize,
    ) -> StreamObject {
        use std::io::Write;

        // Apply PNG Up predictor (type 2): prefix each row with filter byte 2.
        // Row i: filter_byte=2, then delta from previous row.
        let row_bytes = columns;
        let mut predicted = Vec::new();
        let num_rows = raw_entries.len() / row_bytes;
        let mut prev_row: Vec<u8> = vec![0u8; row_bytes];
        for r in 0..num_rows {
            predicted.push(2u8); // PNG Up filter
            let row_start = r * row_bytes;
            for c in 0..row_bytes {
                let cur = raw_entries[row_start + c];
                let above = prev_row[c];
                predicted.push(cur.wrapping_sub(above));
            }
            prev_row = raw_entries[row_start..row_start + row_bytes].to_vec();
        }

        // Compress with zlib
        let mut encoder =
            flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
        encoder.write_all(&predicted).unwrap();
        let compressed = encoder.finish().unwrap();

        let mut stream = build_xref_stream(w, index, size, compressed);
        let dictionary = &mut stream.dictionary;
        dictionary.insert(
            Vec::from(b"Filter"),
            pdf_object_reader::pdf_string::PdfString::from(
                b"FlateDecode",
                pdf_object_reader::string_kind::StringKind::Name,
            ),
        );
        dictionary.insert(
            Vec::from(b"DecodeParms"),
            ObjectVariant::Dictionary(Dictionary::from_iter(vec![
                (
                    Vec::from(b"Columns"),
                    ObjectVariant::Integer(columns as i64),
                ),
                (Vec::from(b"Predictor"), ObjectVariant::Integer(12)),
            ])),
        );
        stream
    }

    #[test]
    fn test_parse_xref_stream_flatedecode_with_predictor() {
        // Simulates /W[1 3 1] /Filter/FlateDecode /DecodeParms<</Columns 5/Predictor 12>>
        // which linearized documents commonly use.
        let mut raw_entries = Vec::new();
        // Entry 0: free, next=0, gen=255
        raw_entries.extend_from_slice(&[0, 0, 0, 0, 255]);
        // Entry 1: normal at offset 1000, gen=0
        raw_entries.extend_from_slice(&[1, 0, 3, 232, 0]); // 1000 = 0x03E8
        // Entry 2: normal at offset 2000, gen=0
        raw_entries.extend_from_slice(&[1, 0, 7, 208, 0]); // 2000 = 0x07D0
        // Entry 3: compressed in stream obj 1, index 0
        raw_entries.extend_from_slice(&[2, 0, 0, 1, 0]);

        let stream = build_compressed_xref_stream(
            [1, 3, 1],
            None,
            4,
            raw_entries,
            5, // columns = w1+w2+w3
        );
        let entries = parse_xref_stream(stream).unwrap();

        assert_eq!(entries.len(), 4);

        let e0 = &entries[&0];
        assert!(e0.is_free());

        let e1 = &entries[&1];
        assert_eq!(e1.byte_offset(), Some(1000));

        let e2 = &entries[&2];
        assert_eq!(e2.byte_offset(), Some(2000));

        let e3 = &entries[&3];
        assert_eq!(e3, &CrossReferenceEntryType::new_compressed(1));
    }
}
