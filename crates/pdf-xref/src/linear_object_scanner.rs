//! Linear object discovery for PDFs without a usable cross-reference table.
//!
//! A PDF normally locates indirect objects through `startxref` and one or more
//! cross-reference sections. When that index is absent, the parser has no trustworthy
//! offsets and must reconstruct a minimal table from the file bytes. This module owns
//! that recovery-only scan.
//!
//! The scanner does not accept every object-shaped byte sequence it encounters. At a
//! PDF token boundary it probes a complete indirect object or trailer with an
//! independent parser. A successful object probe advances past the entire object,
//! including any stream body, so syntax embedded inside a stream is not indexed as a
//! top-level object. A failed probe consumes only one byte in the outer scanner and the
//! search continues without committing partial parser state.
//!
//! Duplicate object numbers are resolved in file order: later complete declarations
//! replace earlier ones, matching the usual incremental-update semantics. Likewise,
//! the last successfully parsed trailer that directly contains `/Root` is retained.
//! Cross-reference stream dictionaries (`/Type /XRef`) count as trailers too, since
//! files that use them have no `trailer` keyword. Their decoded entries supply the
//! objects stored in object streams, which a byte scan cannot see; their byte offsets
//! are not trusted, since the scan has located every object it can parse directly.
//! When no rooted trailer parses, as in a file cut off inside its trailer, the newest
//! object whose `/Type` is `/Catalog` becomes the root instead. Recovery succeeds only
//! when that root reference names an object discovered by the scan. These checks reduce false positives, but arbitrary byte scanning is inherently
//! less authoritative than a valid cross-reference section; callers should enter this
//! path only after normal xref discovery has failed, or to complete a section that was
//! found only by searching near a declared offset that named none.

use std::collections::BTreeMap;

use pdf_object_reader::{
    dictionary::Dictionary, object_id::ObjectId, object_variant::ObjectVariant,
};

use pdf_parser::{
    error::ParserError,
    indirect_object::{IndirectValue, StreamHeader},
    parser::PdfParser,
};

use crate::{
    cross_reference_table::{CrossReferenceEntryType, CrossReferenceTable},
    error::XrefError,
    trailer::Trailer,
    xref_objects::XrefObjects,
    xref_table_parser::{TRAILER_KEYWORD, XrefTableParser},
};

/// A complete top-level construct accepted by a recovery probe.
///
/// The scanner retains only metadata needed to reconstruct a cross-reference table.
/// Parsed object values are intentionally discarded to avoid building a second object
/// store during indexing.
enum ScanCandidate {
    /// An indirect object declaration and the generation recorded in its header.
    ///
    /// `xref_stream` holds a rooted cross-reference stream object: its dictionary as the
    /// trailer, with the entries its data decodes to, or none when it cannot be decoded.
    IndirectObject {
        object_number: u32,
        generation_number: u16,
        xref_stream: Option<CrossReferenceTable>,
        /// Whether the object is a dictionary with `/Type /Catalog`.
        is_catalog: bool,
    },
    /// A trailer dictionary that directly exposes the document catalog through `/Root`.
    Trailer(Trailer),
}

/// Every object declaration a scan found, and the newest rooted trailer among them.
pub(crate) struct ScannedObjects {
    /// Entries keyed by object number: the newest direct declaration of each, then the
    /// compressed entries of rooted cross-reference streams for numbers not declared.
    pub(crate) entries: BTreeMap<u32, CrossReferenceEntryType>,
    /// The newest trailer or cross-reference stream dictionary with a direct `/Root`.
    pub(crate) trailer: Option<Trailer>,
    /// The newest object declared as a dictionary with `/Type /Catalog`.
    pub(crate) catalog: Option<ObjectId>,
}

/// An accepted candidate and the absolute position immediately after it.
struct ScanMatch {
    candidate: ScanCandidate,
    end: usize,
}

/// Reconstructs cross-reference entries by scanning complete top-level PDF constructs.
///
/// The scanner owns an independent [`PdfParser`] over the original immutable input.
/// It never changes the cursor or nesting state of the parser supplied to [`Self::new`].
pub(crate) struct LinearObjectScanner<'input> {
    parser: PdfParser<'input>,
    /// The builder's objects, through which stream dictionaries are read.
    objects: &'input XrefObjects<'input>,
}

impl<'input> LinearObjectScanner<'input> {
    /// Creates an independent recovery scanner over the parser's complete input.
    ///
    /// Scanning always begins at byte zero, regardless of the supplied parser's current
    /// position. Only the input slice and its lifetime are shared.
    pub(crate) fn new(parser: &PdfParser<'input>, objects: &'input XrefObjects<'input>) -> Self {
        Self {
            parser: PdfParser::from(parser.input()),
            objects,
        }
    }

    /// Scans the input and constructs a minimal usable cross-reference table.
    ///
    /// A table is returned only if [`Self::index`] found at least one object and a
    /// retained trailer whose `/Root` points to one of those objects. Without a rooted
    /// trailer, a trailer whose `/Root` names the newest catalog object stands in for it.
    ///
    /// # Errors
    ///
    /// Returns [`XrefError::MissingStartXref`] when no rooted, internally connected
    /// reconstruction can be produced, and propagates [`Self::index`] errors.
    pub(crate) fn scan(&self) -> Result<CrossReferenceTable, XrefError> {
        let ScannedObjects {
            entries,
            trailer,
            catalog,
        } = self.index()?;
        let trailer = trailer
            .or_else(|| {
                catalog.map(|catalog| {
                    let root = Dictionary::from_entries([(
                        b"Root".as_slice(),
                        ObjectVariant::Reference(catalog),
                    )]);
                    Trailer::new(Box::new(root), None)
                })
            })
            .ok_or(XrefError::MissingStartXref)?;
        let table = CrossReferenceTable::new(entries, trailer);
        // Merely finding a `/Root` key is insufficient: arbitrary stream bytes can
        // resemble a trailer. Requiring its referenced object number to have a complete
        // scanned declaration gives the reconstructed table a minimally connected root.
        if table.entries.is_empty() || !table.indexes_catalog() {
            return Err(XrefError::MissingStartXref);
        }

        Ok(table)
    }

    /// Scans the input for every complete object declaration and rooted trailer.
    ///
    /// Whitespace, comments, file headers, and unrelated bytes are skipped. At each
    /// plausible token start, [`Self::candidate_at`] attempts a non-mutating complete
    /// parse. Successful objects advance the outer cursor past their full extent;
    /// unsuccessful probes advance it by one byte so later valid declarations remain
    /// discoverable.
    ///
    /// Inserting entries in byte order means the newest complete declaration of an
    /// object number wins. The same rule retains the newest rooted trailer. Compressed
    /// entries of rooted cross-reference streams are added last, for object numbers the
    /// scan did not find.
    ///
    /// # Errors
    ///
    /// Parser offset errors are propagated if an accepted candidate reports an invalid
    /// end position.
    pub(crate) fn index(&self) -> Result<ScannedObjects, XrefError> {
        let mut objects = BTreeMap::new();
        let mut compressed = BTreeMap::new();
        let mut trailer = None;
        let mut catalog = None;
        let mut scanner = self.parser.at_offset(0)?;

        loop {
            // Comments must be skipped as units; otherwise object-shaped comment text
            // could be revisited one byte at a time and accepted as top-level syntax.
            // Incremental PDFs may contain older %%EOF markers before newer revisions,
            // so those are skipped as separators too.
            scanner.skip_whitespace_and_all_comments();
            if scanner.peek_byte().is_none() {
                break;
            }

            let position = scanner.position();
            let Some(ScanMatch { candidate, end }) = self.candidate_at(position) else {
                // A failed probe is deliberately non-committing. Moving one byte keeps
                // the scan exhaustive without trusting a partial parse.
                let _ = scanner.read_byte();
                continue;
            };

            match candidate {
                ScanCandidate::IndirectObject {
                    object_number,
                    generation_number,
                    xref_stream,
                    is_catalog,
                } => {
                    if is_catalog {
                        catalog = Some(ObjectId::new(object_number, generation_number));
                    }
                    // BTreeMap::insert replaces an older declaration of the same object
                    // number, which models incremental updates encountered in file order.
                    let _ = objects.insert(
                        object_number,
                        CrossReferenceEntryType::new_normal(position, generation_number),
                    );
                    if let Some(xref_stream) = xref_stream {
                        compressed.extend(xref_stream.entries.into_iter().filter(|(_, entry)| {
                            matches!(entry, CrossReferenceEntryType::Compressed { .. })
                        }));
                        trailer = Some(xref_stream.trailer);
                    }
                }
                // Later rooted trailers supersede earlier revisions.
                ScanCandidate::Trailer(candidate) => trailer = Some(candidate),
            }
            // Resume after the complete accepted construct. In particular, this skips
            // any object-like bytes that appeared inside its stream payload.
            scanner = self.parser.at_offset(end)?;
        }

        // An object declared directly in the file is authoritative over the index.
        for (object_number, entry) in compressed {
            let _ = objects.entry(object_number).or_insert(entry);
        }
        Ok(ScannedObjects {
            entries: objects,
            trailer,
            catalog,
        })
    }

    /// Classifies and completely probes a candidate beginning at `position`.
    ///
    /// Only ASCII digits and `t` can begin constructs relevant to reconstruction, so
    /// the first-byte dispatch avoids invoking the object parser at every input byte.
    /// The token-boundary check rejects matches embedded in longer regular tokens.
    ///
    /// Returns the accepted construct together with the absolute position immediately
    /// after it. Any syntax or bounds error makes the position a non-candidate.
    fn candidate_at(&self, position: usize) -> Option<ScanMatch> {
        if !self.parser.is_token_start_at(position) {
            return None;
        }

        match self.parser.input().get(position).copied()? {
            byte if byte.is_ascii_digit() => self.indirect_object_at(position),
            b't' => self.rooted_trailer_at(position),
            _ => None,
        }
    }

    /// Probes a complete indirect object beginning at `position`.
    ///
    /// A fresh parser makes the probe transactional: failure cannot disturb the outer
    /// scan. On success only the identifier and final cursor are retained; the parsed
    /// value existed solely to prove the declaration's extent and structural validity.
    fn indirect_object_at(&self, position: usize) -> Option<ScanMatch> {
        let mut probe = self.parser.at_offset(position).ok()?;
        let candidate = self.scan_indirect_object(&mut probe).ok()?;
        Some(ScanMatch {
            candidate,
            end: probe.position(),
        })
    }

    /// Parses one indirect object far enough to determine its complete byte extent.
    ///
    /// The cross-reference table does not exist yet, so the builder's objects are empty
    /// and references are not followed. A stream's body is located by
    /// [`PdfParser::recover_stream_body`], using only a direct `/Length` as its hint.
    /// Stream objects require an explicit `endobj`, preventing recovered stream
    /// terminators from swallowing or manufacturing adjacent objects. Non-stream objects
    /// retain the parser's narrowly defined implicit-`endobj` recovery behavior.
    ///
    /// A stream whose dictionary has `/Type /XRef` and a direct `/Root` also yields the
    /// table it decodes to, since cross-reference stream files have no `trailer` keyword.
    /// A stream that cannot be decoded yields its dictionary as the trailer alone.
    ///
    /// On success `probe` points immediately after the object terminator.
    ///
    /// # Errors
    ///
    /// Returns an error for an invalid indirect-object header, malformed value, stream
    /// without a dictionary, unrecoverable stream boundary, or invalid terminator.
    fn scan_indirect_object(
        &self,
        probe: &mut PdfParser<'input>,
    ) -> Result<ScanCandidate, XrefError> {
        let object_start = probe.position();
        let identifier = probe.parse_indirect_object_id().ok_or(
            ParserError::ExpectedIndirectObjectDeclaration {
                position: object_start,
            },
        )?;
        let value = probe.parse_indirect_object_value(identifier)?;
        let is_catalog = matches!(
            &value,
            IndirectValue::Object(ObjectVariant::Dictionary(dictionary))
                if self.objects.has_type(dictionary, b"Catalog")
        );
        let xref_stream = match value {
            IndirectValue::Stream(header) => self.scan_stream(probe, header)?,
            IndirectValue::Object(_) => None,
        };
        Ok(ScanCandidate::IndirectObject {
            object_number: identifier.number,
            generation_number: identifier.generation,
            xref_stream,
            is_catalog,
        })
    }

    /// Skips a stream's body, returning the table it decodes to when it is a rooted
    /// cross-reference stream.
    ///
    /// A rooted stream whose entries cannot be decoded still anchors the catalog through
    /// its dictionary.
    fn scan_stream(
        &self,
        probe: &mut PdfParser<'input>,
        header: StreamHeader,
    ) -> Result<Option<CrossReferenceTable>, XrefError> {
        // A reference or a malformed value is no length: nothing can be resolved yet.
        let body = probe.recover_stream_body(self.objects.length(&header).ok())?;
        let dictionary = header.dictionary();
        if !self.objects.has_type(dictionary, b"XRef") || dictionary.get(b"Root").is_none() {
            return Ok(None);
        }

        Ok(self.objects.read_xref_stream(header, body)?.map(|section| {
            CrossReferenceTable::new(section.entries.unwrap_or_default(), section.trailer)
        }))
    }

    /// Probes a complete trailer that directly exposes `/Root`.
    ///
    /// Checking the literal prefix is a cheap rejection before constructing a parser.
    /// [`XrefTableParser::trailer`] then validates the complete trailer syntax. Trailers
    /// that rely on an older trailer for `/Root` are ignored because a linear recovery
    /// table needs one self-contained anchor to the catalog.
    ///
    /// Returns the parsed trailer and the absolute end of the probe, or `None` for any
    /// mismatch, parsing error, or missing direct `/Root` entry.
    fn rooted_trailer_at(&self, position: usize) -> Option<ScanMatch> {
        let input = self.parser.input().get(position..)?;
        if !input.starts_with(TRAILER_KEYWORD) {
            return None;
        }

        let mut probe = self.parser.at_offset(position).ok()?;
        let trailer = XrefTableParser::new(&mut probe).trailer().ok()?;
        let _ = trailer.dictionary.get(b"Root")?;
        Some(ScanMatch {
            candidate: ScanCandidate::Trailer(trailer),
            end: probe.position(),
        })
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use bytes::Bytes;

    use super::*;

    /// Scans a copy of `input` with a fresh scanner.
    fn scan(input: &[u8]) -> Result<CrossReferenceTable, XrefError> {
        let input = Bytes::copy_from_slice(input);
        LinearObjectScanner::new(&PdfParser::from(input.as_ref()), &XrefObjects::new(&input)).scan()
    }

    #[test]
    fn scans_objects_and_prefers_the_latest_declaration() {
        let input =
            b"%PDF-1.7\n1 0 obj\nnull\nendobj\n1 2 obj\n42\nendobj\ntrailer\n<< /Root 1 0 R >>\n";
        let latest_offset = input
            .windows(b"1 2 obj".len())
            .position(|window| window == b"1 2 obj")
            .unwrap();

        let table = scan(input.as_slice()).unwrap();
        let object = table.entries.get(&1).expect("object 1 should be indexed");

        assert_eq!(
            object,
            &CrossReferenceEntryType::new_normal(latest_offset, 2)
        );
    }

    #[test]
    fn skips_object_syntax_inside_a_direct_length_stream() {
        let fake_object = b"99 0 obj\nnull\nendobj\n";
        let input = format!(
            "%PDF-1.7\n1 0 obj\n<< /Length {} >>\nstream\n{}endstream\nendobj\ntrailer\n<< /Root 1 0 R >>\n",
            fake_object.len(),
            String::from_utf8_lossy(fake_object)
        );

        let table = scan(input.as_bytes()).unwrap();

        assert_eq!(table.entries.len(), 1);
        assert!(!table.entries.contains_key(&99));
    }

    #[test]
    fn skips_object_syntax_inside_top_level_comments() {
        let input = b"%PDF-1.7\n% 99 0 obj null endobj\n1 0 obj\nnull\nendobj\ntrailer\n<< /Root 1 0 R >>\n";

        let table = scan(input.as_slice()).unwrap();

        assert_eq!(table.entries.len(), 1);
        assert!(!table.entries.contains_key(&99));
    }

    #[test]
    fn skips_stream_with_a_forward_indirect_length() {
        let payload = b"endstream\n99 0 obj\nnull\nendobj\n";
        let input = format!(
            "%PDF-1.7\n1 0 obj\n<< /Length 2 0 R >>\nstream\n{}endstream\nendobj\n2 0 obj\n{}\nendobj\ntrailer\n<< /Root 1 0 R >>\n",
            String::from_utf8_lossy(payload),
            payload.len()
        );

        let table = scan(input.as_bytes()).unwrap();

        assert_eq!(table.entries.len(), 2);
        assert!(table.entries.contains_key(&1));
        assert!(table.entries.contains_key(&2));
        assert!(!table.entries.contains_key(&99));
    }

    #[test]
    fn recovers_stream_with_missing_length() {
        let payload = b"endstream\n99 0 obj\nnull\nendobj\n";
        let input = format!(
            "%PDF-1.7\n1 0 obj\n<< >>\nstream\n{}endstream\nendobj\ntrailer\n<< /Root 1 0 R >>\n",
            String::from_utf8_lossy(payload),
        );

        let table = scan(input.as_bytes()).unwrap();

        assert_eq!(table.entries.len(), 1);
        assert!(table.entries.contains_key(&1));
        assert!(!table.entries.contains_key(&99));
    }

    #[test]
    fn recovers_stream_with_incorrect_direct_length() {
        let input = b"%PDF-1.7\n1 0 obj\n<< /Length 2 >>\nstream\nHello World\nendstream\nendobj\ntrailer\n<< /Root 1 0 R >>\n";

        let table = scan(input.as_slice()).unwrap();

        assert_eq!(table.entries.len(), 1);
        assert!(table.entries.contains_key(&1));
    }

    #[test]
    fn requires_a_trailer_root_that_was_indexed() {
        let input = b"%PDF-1.7\n1 0 obj\nnull\nendobj\ntrailer\n<< /Root 2 0 R >>\n";

        let error =
            scan(input.as_slice()).expect_err("the missing root object should reject recovery");

        assert!(matches!(error, XrefError::MissingStartXref));
    }

    /// Indexes the page tree of a file whose malformed objects used to hide it: an
    /// unclosed array, an unclosed dictionary, a stream whose `/Length` runs past later
    /// objects, and a page-tree node that only the xref stream's entries can locate.
    #[test]
    fn indexes_objects_hidden_by_malformed_syntax() {
        let mut input = b"%PDF-1.7\n\
            1 0 obj <</Type/Catalog/Pages 7 0 R>> endobj\n\
            2 0 obj <</Kids[3 0 R>> endobj\n\
            3 0 obj <</Parent 2 0 R endobj\n\
            4 0 obj <</Length 999>> stream\nabc\nendstream\nendobj\n\
            5 0 obj null endobj\n\
            6 0 obj <</Type/ObjStm/N 1/First 4/Length 6>> stream\n7 0 42\nendstream\nendobj\n\
            8 0 obj <</Type/XRef/Root 1 0 R/Size 9/W[1 1 1]/Index[7 1]/Length 3>> stream\n"
            .to_vec();
        input.extend_from_slice(b"\x02\x06\x00\nendstream\nendobj\n");

        let table = scan(input.as_slice()).unwrap();

        for object_number in [1, 2, 3, 4, 5, 6, 8] {
            assert!(
                matches!(
                    table.entries.get(&object_number),
                    Some(CrossReferenceEntryType::Normal { .. })
                ),
                "object {object_number} should be indexed",
            );
        }
        assert_eq!(
            table.entries.get(&7),
            Some(&CrossReferenceEntryType::new_compressed(6))
        );
    }
}
