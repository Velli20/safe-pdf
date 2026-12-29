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
//! that module's linear object reconstruction. A chain whose section was found only by
//! searching near a wrong offset, or whose `/Prev` names no section, is completed from the
//! same reconstruction.

use std::collections::{BTreeMap, HashSet, btree_map::Entry};

use bytes::Bytes;
use pdf_object_reader::{
    cross_reference_table::{CrossReferenceEntryType, CrossReferenceTable},
    trailer::Trailer,
};
use pdf_parser::parser::PdfParser;

use crate::{error::XrefError, xref_objects::XrefObjects, xref_recovery::XrefRecovery};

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
/// The builder owns a parser cursor over the complete input. Temporary probes are forked
/// from it, so building a table never moves it.
pub struct XrefBuilder<'input> {
    parser: PdfParser<'input>,
    /// The direct values readable while the table is built.
    objects: XrefObjects<'input>,
}

impl<'input> XrefBuilder<'input> {
    /// Creates a builder over a complete PDF input.
    ///
    /// Cross-reference stream bodies share `input`'s allocation.
    pub fn new(input: &'input Bytes) -> Self {
        Self {
            parser: PdfParser::from(input.as_ref()),
            objects: XrefObjects::new(input),
        }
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
    /// fail and reconstruction cannot produce a rooted table; without any marker, the
    /// reconstruction error.
    pub fn build(&self) -> Result<CrossReferenceTable, XrefError> {
        let mut last_error = None;

        for marker in self.startxref_markers() {
            match self.merge_chain(marker) {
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
    /// occurs on forked cursors and leaves `self.parser` unchanged. Whether a marker's
    /// offset points to an xref section is checked by [`Self::build`].
    fn startxref_markers(&self) -> Vec<StartXref> {
        let input = self.parser.input();
        let mut document_start = 0;
        let mut markers = Vec::new();
        for (position, window) in input.windows(STARTXREF_KEYWORD.len()).enumerate() {
            if window.starts_with(HEADER_PREFIX) {
                document_start = position;
            }
            if window != STARTXREF_KEYWORD {
                continue;
            }
            let offset = self.parser.at_offset(position).and_then(|mut probe| {
                probe.read_keyword(STARTXREF_KEYWORD)?;
                probe.read_number::<usize>()
            });

            if let Ok(offset) = offset {
                markers.push(StartXref {
                    offset,
                    document_start,
                });
            }
        }

        markers.reverse();
        markers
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
    /// The merged trailer's offset is the marker's, or `None` when a section was not usable
    /// where it was declared.
    ///
    /// The merged table must validate against the source bytes. When a section was
    /// found only by searching near a wrong offset, the objects it omits are then added
    /// from a linear scan.
    ///
    /// A `/Prev` that names no section ends the chain without discarding the newer
    /// revisions already read. The objects of the lost revisions, which can include the
    /// catalog, are then added from a linear scan before the table is validated.
    ///
    /// # Errors
    ///
    /// Returns an error if the marker's own section or an auxiliary stream cannot be parsed
    /// or recovered, `/Prev` or
    /// `/XRefStm` is not a usable direct number, no trailer can be selected, or the
    /// merged table does not validate.
    fn merge_chain(&self, marker: StartXref) -> Result<CrossReferenceTable, XrefError> {
        let mut entries = BTreeMap::new();
        let mut visited_offsets = HashSet::from([marker.offset]);
        let mut trailer = None;
        let mut recovery = XrefRecovery::new(&self.parser, &self.objects);
        recovery.detect_document_start(marker.offset, marker.document_start);

        let mut section = Some(recovery.parse_section_with_recovery(marker.offset)?);
        while let Some(table) = section {
            let auxiliary_offset = self.objects.trailer_offset(&table.trailer, b"XRefStm")?;
            let previous_offset = self.objects.trailer_offset(&table.trailer, b"Prev")?;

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

            section = previous_offset
                .filter(|offset| visited_offsets.insert(*offset))
                .and_then(|offset| recovery.parse_previous_section(offset));
        }

        let mut trailer = trailer.ok_or(XrefError::MissingStartXref)?;
        trailer.offset = recovery.confirmed_offset(marker.offset);
        let table = recovery.fill_missing_revisions(CrossReferenceTable::new(entries, trailer));
        recovery
            .validate(table, marker.offset)
            .map(|table| recovery.fill_relocated_gaps(table))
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

#[cfg(test)]
mod tests {
    use super::*;

    /// Verifies scanning for `startxref` does not move the builder's cursor.
    #[test]
    fn startxref_scan_restores_parser_position() {
        let data = Bytes::from_static(b"startxref\n12\n");
        let builder = XrefBuilder::new(&data);

        let markers = builder.startxref_markers();

        assert_eq!(
            markers,
            vec![StartXref {
                offset: 12,
                document_start: 0
            }]
        );
        assert_eq!(builder.parser.position(), 0);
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

        let table = XrefBuilder::new(&Bytes::from(data)).build().unwrap();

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

    /// Verifies updates whose `/Prev` names no section keep their own objects, and take the
    /// newest declaration of every other object from the file.
    #[test]
    fn updates_with_unusable_previous_offset_keep_the_newest_revision() {
        let mut data = String::from("%PDF-1.7\n");
        // Later updates replace the offsets of the objects they declare again.
        let mut expected = BTreeMap::new();
        let mut append = |objects: &[(u32, &str)], trailer: &str| {
            let mut rows = String::new();
            for (number, body) in objects {
                let entry = CrossReferenceEntryType::new_normal(data.len(), 0);
                let _ = expected.insert(*number, entry);
                rows.push_str(&format!("{number} 1\n{:010} 00000 n \n", data.len()));
                data.push_str(&format!("{number} 0 obj\n{body}\nendobj\n"));
            }
            let xref = data.len();
            data.push_str(&format!(
                "xref\n{rows}trailer\n<< /Size 5 /Root 1 0 R {trailer} >>\n\
                 startxref\n{xref}\n%%EOF\n"
            ));
        };
        append(
            &[
                (1, "<< /Type /Catalog /Pages 2 0 R >>"),
                (2, "<< /Type /Pages /Kids [] /Count 0 >>"),
                (3, "(original)"),
                (4, "(original)"),
            ],
            "",
        );
        append(&[(3, "(middle)"), (4, "(middle)")], "/Prev 0");
        append(&[(4, "(newest)")], "/Prev 0");

        let table = XrefBuilder::new(&Bytes::from(data)).build().unwrap();

        assert_eq!(table.entries, expected);
        assert_eq!(table.trailer.offset, None);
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
            (Entry::Free, Entry::new_normal(100, 1), false),
            (Entry::new_normal(900, 0), Entry::Free, false),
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
