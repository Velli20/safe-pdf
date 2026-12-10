//! Strict cross-reference discovery and parsing.
//!
//! This module owns the normal PDF path: locating numeric `startxref` values,
//! parsing traditional tables or xref streams at exact offsets, and merging `/Prev`
//! and `/XRefStm` chains. Malformed-file heuristics live in the private
//! `xref_recovery` module and are invoked only when the strict operation they
//! supplement cannot succeed.
//!
//! PDF revisions are processed newest first. Entries from the first section that
//! mentions an object number remain authoritative; older `/Prev` sections fill missing
//! numbers and override an in-use entry only with an in-use entry of a higher generation.
//! In a hybrid-reference revision, the traditional table is merged before its `/XRefStm`
//! stream for the same reason. A set of visited offsets prevents malformed cyclic chains
//! from looping forever.
//!
//! Exact section parsing is deliberately separate from repair.
//! `XrefRecovery::parse_section_at` accepts only the syntax located at the supplied byte
//! offset and never searches the surrounding input. The builder delegates to the private
//! `XrefRecovery` type when exact parsing or offset validation fails, keeping the normal
//! parser reusable by recovery probes without embedding heuristics in it. When no declared
//! marker yields a table that can reach the document catalog, the builder falls back to
//! that module's linear object reconstruction.

use std::collections::{BTreeMap, HashSet, btree_map::Entry};

use pdf_object_reader::{
    EmptySource, ObjectReader,
    cross_reference_table::{CrossReferenceEntryType, CrossReferenceTable},
    trailer::Trailer,
};

use crate::{error::ParserError, parser::PdfParser, xref_recovery::XrefRecovery};

const STARTXREF_KEYWORD: &[u8] = b"startxref";
const HEADER_PREFIX: &[u8] = b"%PDF-";

/// A numeric `startxref` declaration and the document it belongs to.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct StartXref {
    /// Declared location of the cross-reference section.
    offset: usize,
    /// Position of the last `%PDF-` header before the marker, or zero without one.
    document_start: usize,
}

/// Identifies the syntax used by a strictly parsed cross-reference section.
///
/// Recovery uses the source kind to choose an offset-repair policy: traditional tables
/// and xref streams have different failure modes and must not be repaired equally
/// aggressively.
#[derive(Clone, Copy, Eq, PartialEq)]
pub(crate) enum XrefSectionKind {
    /// A textual `xref` table followed by a trailer dictionary.
    Traditional,
    /// An indirect stream object whose dictionary has `/Type /XRef` semantics.
    Stream,
}

/// A strictly parsed cross-reference table paired with its original syntax.
///
/// The common table representation lets chain merging ignore whether entries came from
/// rows or decoded stream fields, while `kind` preserves the information recovery needs
/// when validating their offsets.
pub(crate) struct ParsedXrefSection {
    /// Syntax that produced `table`.
    pub(crate) kind: XrefSectionKind,
    /// Parsed entries and trailer metadata for this one revision section.
    pub(crate) table: CrossReferenceTable,
}

/// Coordinates cross-reference discovery, revision traversal, and precedence.
///
/// The builder owns an independent parser cursor over the complete input. Temporary
/// probes are forked from it, so building a table never mutates the user's parser.
struct XrefBuilder<'input> {
    parser: PdfParser<'input>,
    /// The indirect objects readable while the table is built: none yet, so references
    /// read as null and only direct values, such as a stream's `/Length`, are used.
    objects: ObjectReader<EmptySource>,
}

impl<'input> XrefBuilder<'input> {
    /// Creates a builder around an already independent parser cursor.
    ///
    /// Callers normally provide a parser positioned at byte zero. The cursor itself is
    /// used only as the source for further independent probes.
    fn new(parser: PdfParser<'input>) -> Self {
        Self {
            parser,
            objects: ObjectReader::new(EmptySource),
        }
    }

    /// Forks the builder at an absolute byte offset without changing this builder.
    ///
    /// This is used to validate individual `startxref` markers. Bounds failures are
    /// propagated as parser errors instead of creating a partial probe.
    fn at_offset(&self, offset: usize) -> Result<Self, ParserError> {
        Ok(Self::new(self.parser.at_offset(offset)?))
    }

    /// Builds the best complete cross-reference table reachable from the file tail.
    ///
    /// Every syntactically numeric `startxref` value is tried newest first. A candidate
    /// succeeds only when its revision chain can be merged and the resulting table both
    /// validates against real indirect-object headers and anchors the document catalog.
    /// If a newer marker is corrupt, an older marker may still recover a usable revision.
    ///
    /// Linear object reconstruction is the last resort. It runs when no numeric marker
    /// exists at all, and also when every declared marker fails: a file can carry a
    /// syntactically valid but empty or catalog-less section, which is no more usable than
    /// a missing one. The specific candidate error is preferred over the reconstruction
    /// error so a genuinely unrecoverable file still reports why its markers failed.
    ///
    /// # Errors
    ///
    /// Returns the last section, chain, or validation error when all discovered offsets
    /// fail and reconstruction cannot produce a rooted table. Missing-marker
    /// reconstruction errors and input offset errors are propagated.
    fn build(&mut self) -> Result<CrossReferenceTable, ParserError> {
        let markers = match self.startxref_markers() {
            Ok(markers) => markers,
            Err(ParserError::MissingStartXref) => {
                return XrefRecovery::new(&self.parser, &self.objects).rebuild_without_xref();
            }
            Err(error) => return Err(error),
        };
        let mut last_error = None;

        for marker in markers {
            match self.merge_chain(marker).and_then(|table| {
                XrefRecovery::new(&self.parser, &self.objects).validate(table, marker.offset)
            }) {
                Ok(table) => return Ok(table),
                Err(error) => last_error = Some(error),
            }
        }

        match XrefRecovery::new(&self.parser, &self.objects).rebuild_without_xref() {
            Ok(table) => Ok(table),
            Err(error) => Err(last_error.unwrap_or(error)),
        }
    }

    /// Discovers syntactically valid numeric `startxref` declarations.
    ///
    /// Raw byte-window scanning first finds every possible keyword occurrence. Each
    /// occurrence is then parsed through [`PdfParser::read_keyword`], which rejects text
    /// embedded in a longer regular token, followed by an unsigned decimal offset.
    /// Malformed occurrences are ignored independently so junk near one marker cannot
    /// hide an older valid revision.
    ///
    /// The same pass tracks the `%PDF-` header each marker follows, because a document
    /// appended to other bytes can count its offsets from its own header.
    ///
    /// The returned markers are in reverse file order, newest first. All parsing
    /// occurs on forked cursors and leaves `self.parser` unchanged.
    ///
    /// # Errors
    ///
    /// Returns [`ParserError::MissingStartXref`] if no occurrence contains a valid
    /// numeric value. It does not check whether any returned offset points to an xref
    /// section; that is the responsibility of [`Self::build`].
    fn startxref_markers(&self) -> Result<Vec<StartXref>, ParserError> {
        let input = self.parser.tokenizer.input;
        let mut document_start = 0;
        let mut markers = Vec::new();
        for (position, window) in input.windows(STARTXREF_KEYWORD.len()).enumerate() {
            if window.starts_with(HEADER_PREFIX) {
                document_start = position;
            }
            if window != STARTXREF_KEYWORD {
                continue;
            }
            let offset = self.at_offset(position).and_then(|mut builder| {
                builder.parser.read_keyword(STARTXREF_KEYWORD)?;
                builder.parser.read_number::<usize>(true)
            });

            if let Ok(offset) = offset {
                markers.push(StartXref {
                    offset,
                    document_start,
                });
            }
        }

        if markers.is_empty() {
            Err(ParserError::MissingStartXref)
        } else {
            markers.reverse();
            Ok(markers)
        }
    }

    /// Traverses and merges the revision chain beginning at `marker`.
    ///
    /// The current section is parsed before following its trailer's `/Prev`, so
    /// [`Self::merge_entries`] naturally preserves newer declarations. `/XRefStm`
    /// identifies an auxiliary xref stream in the same hybrid revision; its entries are
    /// merged after the traditional section, leaving traditional rows authoritative for
    /// duplicate object numbers.
    ///
    /// A single visited-offset set covers both links. This prevents cycles through
    /// `/Prev`, repeated auxiliary streams, and cross-links between the two. Trailer
    /// selection is handled separately because an otherwise useful newer trailer may
    /// omit `/Root` and rely on an earlier revision.
    ///
    /// All offsets followed here are as declared. When they count from the marker's own
    /// document header, the recovery context translates them to file positions.
    ///
    /// # Errors
    ///
    /// Returns an error if a section cannot be parsed or recovered, `/Prev` or
    /// `/XRefStm` is not a usable direct number, or no trailer can be selected.
    fn merge_chain(&self, marker: StartXref) -> Result<CrossReferenceTable, ParserError> {
        let mut entries = BTreeMap::new();
        let mut visited_offsets = HashSet::new();
        let mut current_offset = marker.offset;
        let mut trailer = None;
        let mut recovery = XrefRecovery::new(&self.parser, &self.objects);
        recovery.detect_document_start(marker.offset, marker.document_start);

        while visited_offsets.insert(current_offset) {
            let table = recovery.parse_section_with_recovery(current_offset)?;
            let auxiliary_offset = self.trailer_offset(&table.trailer, b"XRefStm")?;
            let previous_offset = self.trailer_offset(&table.trailer, b"Prev")?;

            // The loop walks newest to oldest, so the first visible declaration of each
            // object number stands unless an older one has a higher generation.
            Self::merge_entries(&mut entries, table.entries);

            if let Some(offset) = auxiliary_offset
                && visited_offsets.insert(offset)
            {
                let auxiliary_table = recovery.parse_section_with_recovery(offset)?;
                // Traditional entries are authoritative in hybrid revisions.
                Self::merge_entries(&mut entries, auxiliary_table.entries);
            }

            Self::prefer_newer_trailer(&mut trailer, table.trailer);

            let Some(previous_offset) = previous_offset else {
                break;
            };
            current_offset = previous_offset;
        }

        let trailer = trailer.ok_or(ParserError::MissingStartXref)?;
        Ok(CrossReferenceTable::new(entries, trailer))
    }

    /// Reads a trailer's byte-offset link, such as `/Prev`; a missing or null one is absent.
    fn trailer_offset(&self, trailer: &Trailer, key: &[u8]) -> Result<Option<usize>, ParserError> {
        Ok(trailer
            .dictionary
            .get(key)
            .map(|offset| self.objects.read::<Option<usize>>(offset))
            .transpose()?
            .flatten())
    }

    /// Adds entries from an older section to those supplied by newer sections.
    ///
    /// Cross-reference precedence is keyed by object number, regardless of whether an
    /// entry is normal, free, or compressed. Consequently a newer free entry also blocks
    /// an older live declaration from being resurrected. The one exception is
    /// [`CrossReferenceEntryType::overrides_newer`]: an update that declares an in-use
    /// object at a lower generation leaves references to the higher generation pointing
    /// at the older declaration.
    fn merge_entries(
        entries: &mut BTreeMap<u32, CrossReferenceEntryType>,
        section_entries: BTreeMap<u32, CrossReferenceEntryType>,
    ) {
        for (object_number, entry) in section_entries {
            match entries.entry(object_number) {
                Entry::Vacant(slot) => {
                    let _ = slot.insert(entry);
                }
                Entry::Occupied(mut slot) if entry.overrides_newer(slot.get()) => {
                    let _ = slot.insert(entry);
                }
                Entry::Occupied(_) => {}
            }
        }
    }

    /// Selects the newest trailer capable of anchoring the document catalog.
    ///
    /// The first trailer encountered is the newest and is retained by default. It is
    /// replaced only when it lacks `/Root` and an older candidate contains one. Once a
    /// rooted trailer has been selected, still older metadata cannot replace it.
    ///
    /// This chooses one complete trailer rather than merging dictionary keys across
    /// revisions; individual inherited relationships are represented by the revision
    /// chain itself.
    fn prefer_newer_trailer(preferred: &mut Option<Trailer>, candidate: Trailer) {
        let should_replace = preferred
            .as_ref()
            .is_some_and(|trailer| trailer.dictionary.get(b"Root").is_none())
            && candidate.dictionary.get(b"Root").is_some();

        if preferred.is_none() || should_replace {
            *preferred = Some(candidate);
        }
    }
}

impl PdfParser<'_> {
    /// Locates cross-reference sections and merges their visible revisions.
    ///
    /// The parser searches `startxref` declarations newest first, follows `/Prev` and
    /// hybrid `/XRefStm` links, applies revision precedence, and validates the merged
    /// object offsets. Exact section parsing is always attempted before malformed
    /// sections or missing tables are delegated to isolated recovery.
    ///
    /// This method operates on independent cursors and leaves the parser position
    /// unchanged.
    ///
    /// # Errors
    ///
    /// Returns an error when neither the marker-driven path nor its applicable recovery
    /// strategy can produce a connected, internally valid cross-reference table.
    pub fn build_xref_table(&self) -> Result<CrossReferenceTable, ParserError> {
        XrefBuilder::new(self.at_offset(0)?).build()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Verifies scanning for `startxref` does not mutate the caller's cursor.
    #[test]
    fn startxref_scan_restores_parser_position() {
        let data = b"startxref\n12\n";
        let parser = PdfParser::from(data.as_slice()).at_offset(4).unwrap();
        let builder = XrefBuilder::new(parser);

        let markers = builder.startxref_markers().unwrap();

        assert_eq!(
            markers,
            vec![StartXref {
                offset: 12,
                document_start: 0
            }]
        );
        assert_eq!(builder.parser.position(), 4);
    }

    /// Verifies a document appended to another one is read through its own offsets, even
    /// though they also name the first document's objects when counted from byte zero.
    #[test]
    fn appended_document_offsets_count_from_its_own_header() {
        let catalog = "1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n";
        let pages = "2 0 obj\n<< /Type /Pages /Kids [] /Count 0 >>\nendobj\n";
        let header = "%PDF-1.7\n";
        let catalog_offset = header.len();
        let pages_offset = catalog_offset + catalog.len();
        let document = |padding: &str| {
            let body = format!("{header}{catalog}{pages}{padding}");
            let xref = body.len();
            format!(
                "{body}xref\n0 3\n0000000000 65535 f \n{catalog_offset:010} 00000 n \n\
                 {pages_offset:010} 00000 n \ntrailer\n<< /Size 3 /Root 1 0 R >>\n\
                 startxref\n{xref}\n%%EOF\n"
            )
        };
        let first = document("");
        // Padding moves the second table so its offset names no section of the first.
        let data = format!("{first}{}", document("% padding\n"));

        let table = PdfParser::from(data.as_bytes()).build_xref_table().unwrap();

        for (number, offset) in [(1, catalog_offset), (2, pages_offset)] {
            assert_eq!(
                table.entries.get(&number),
                Some(&CrossReferenceEntryType::new_normal(
                    first.len() + offset,
                    0
                ))
            );
        }
    }

    /// Verifies an older entry replaces a newer one only as an in-use, higher generation.
    #[test]
    fn merge_entries_prefers_newer_unless_older_in_use_generation_is_higher() {
        use CrossReferenceEntryType as Entry;

        let cases = [
            // An update at a lower generation leaves the referenced generation in place.
            (Entry::new_normal(900, 0), Entry::new_normal(100, 1), true),
            (Entry::new_normal(900, 1), Entry::new_normal(100, 1), false),
            (Entry::new_normal(900, 2), Entry::new_normal(100, 1), false),
            // A placeholder row with no offset declares nothing.
            (Entry::new_normal(900, 0), Entry::new_normal(0, 1), false),
            // Free and compressed entries never lose to or win on generation.
            (Entry::new_free(0, 0), Entry::new_normal(100, 1), false),
            (Entry::new_normal(900, 0), Entry::new_free(0, 65_535), false),
            (Entry::new_compressed(7), Entry::new_normal(100, 1), false),
        ];

        for (newer, older, older_wins) in cases {
            let mut entries = BTreeMap::from([(5, newer.clone())]);
            XrefBuilder::merge_entries(&mut entries, BTreeMap::from([(5, older.clone())]));

            let expected = if older_wins { older } else { newer };
            assert_eq!(entries.get(&5), Some(&expected));
        }
    }
}
