//! Recovery and repair for malformed or absent cross-reference data.
//!
//! Normal cross-reference discovery and exact parsing belong to
//! [`crate::xref_builder`]. This module is the explicit fallback boundary for PDFs
//! whose declared xref locations, rows, or object offsets are unusable. Keeping these
//! heuristics separate prevents tolerant scanning from becoming an implicit part of
//! the normal parser.

use std::{
    cell::OnceCell,
    collections::{BTreeMap, HashMap, HashSet},
    ops::Range,
};

use pdf_object_reader::{
    cross_reference_table::{CrossReferenceEntryType, CrossReferenceTable},
    object_id::ObjectId,
    object_variant::ObjectVariant,
};

use pdf_parser::character_class::is_pdf_whitespace;
use pdf_parser::{
    indirect_object::{IndirectValue, StreamHeader},
    parser::PdfParser,
};

use crate::{
    error::XrefError,
    linear_object_scanner::LinearObjectScanner,
    xref_builder::{ParsedXrefSection, XrefSectionKind},
    xref_objects::XrefObjects,
};

const XREF_KEYWORD: &[u8] = b"xref";
const XREF_RECOVERY_WINDOW: usize = 1024;
const MALFORMED_XREF_SEARCH_WINDOW: usize = 4096;
const MIN_TRADITIONAL_REPAIR_RADIUS: usize = 64;
const XREF_STREAM_REPAIR_RADIUS: usize = 1024;

/// Controls how aggressively parsed object offsets are repaired.
#[derive(Clone, Copy)]
struct OffsetRepairPolicy {
    adjustment: usize,
    search_radius: usize,
    fall_back_to_latest_match: bool,
}

impl OffsetRepairPolicy {
    /// Uses section displacement as a hint and permits whole-file fallback.
    fn traditional(adjustment: usize) -> Self {
        Self {
            adjustment,
            search_radius: adjustment.max(MIN_TRADITIONAL_REPAIR_RADIUS),
            fall_back_to_latest_match: true,
        }
    }

    /// Restricts xref-stream repair to nearby matching object declarations.
    const fn stream() -> Self {
        Self {
            adjustment: 0,
            search_radius: XREF_STREAM_REPAIR_RADIUS,
            fall_back_to_latest_match: false,
        }
    }
}

/// How a cross-reference section was found, from the least recovery to the most.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum SectionRecovery {
    /// It parsed strictly at its declared offset.
    None,
    /// It did not parse strictly at its declared offset.
    InPlace,
    /// It was found only by searching near a declared offset that named none, so the index
    /// may describe another revision than the file's newest.
    Relocated,
    /// A `/Prev` named no section, so the revisions before it are known only from the
    /// objects they declare.
    MissingRevision,
}

/// Owns an independent cursor used exclusively for xref recovery probes.
pub(crate) struct XrefRecovery<'input> {
    parser: PdfParser<'input>,
    /// The builder's objects, through which recovered sections are read.
    objects: &'input XrefObjects<'input>,
    /// File position that declared section and object offsets count from.
    document_start: usize,
    /// The most recovery any section has needed.
    section_recovery: SectionRecovery,
}

impl<'input> XrefRecovery<'input> {
    /// Creates a recovery context over the parser's complete immutable input.
    pub(crate) fn new(parser: &PdfParser<'input>, objects: &'input XrefObjects<'input>) -> Self {
        Self {
            parser: PdfParser::from(parser.input()),
            objects,
            document_start: 0,
            section_recovery: SectionRecovery::None,
        }
    }

    /// Creates an independent recovery probe at an absolute byte offset.
    fn at_offset(&self, offset: usize) -> Result<Self, XrefError> {
        Ok(Self {
            parser: self.parser.at_offset(offset)?,
            objects: self.objects,
            document_start: self.document_start,
            section_recovery: self.section_recovery,
        })
    }

    /// Counts declared offsets from `header_position` when only that reaches a section.
    ///
    /// A document appended to other bytes, such as another complete document, can keep
    /// offsets relative to its own header. Offsets count from the start of the file unless
    /// `section_offset` strictly parses from the header and not from the start of the file.
    pub(crate) fn detect_document_start(&mut self, section_offset: usize, header_position: usize) {
        if header_position != 0
            && self.parse_section_at(section_offset).is_err()
            && self
                .parse_section_at(header_position.saturating_add(section_offset))
                .is_ok()
        {
            self.document_start = header_position;
        }
    }

    /// Returns `declared_offset` as a file position other readers can follow too: `None`
    /// when any section needed recovery or offsets count from an embedded document's header.
    pub(crate) fn confirmed_offset(&self, declared_offset: usize) -> Option<usize> {
        (self.section_recovery == SectionRecovery::None && self.document_start == 0)
            .then_some(declared_offset)
    }

    /// Reconstructs an object index when no numeric `startxref` is available.
    ///
    /// The index describes no section of the file, so its trailer has no offset.
    pub(crate) fn rebuild_without_xref(&self) -> Result<CrossReferenceTable, XrefError> {
        let mut table = LinearObjectScanner::new(&self.parser, self.objects).scan()?;
        table.trailer.offset = None;
        self.validate(table, 0)
    }

    /// Strictly parses a cross-reference section at exactly `offset`.
    ///
    /// Traditional tables begin directly with the `xref` object syntax. Xref streams begin
    /// with an indirect-object header, so the initial identifier probe selects the correct
    /// parsing route without consuming state on failure. No object is loaded at this
    /// stage: section syntax is parsed, but references are not followed, so an xref stream
    /// needs a direct `/Length`.
    ///
    /// The resulting object must be either a traditional table or a stream decodable as an
    /// xref stream. No surrounding search, offset adjustment, or entry repair occurs here,
    /// so recovery can test candidate offsets without duplicating normal parsing behavior.
    ///
    /// # Errors
    ///
    /// Returns [`XrefError::InvalidXrefAtOffset`] when `offset` is outside the input or
    /// the parsed object is not an xref section. Object, stream, filter, and xref-stream
    /// decoding errors are otherwise propagated unchanged.
    pub(crate) fn parse_section_at(&self, offset: usize) -> Result<ParsedXrefSection, XrefError> {
        let mut parser = self
            .parser
            .at_offset(offset)
            .map_err(|_| XrefError::InvalidXrefAtOffset { offset })?;
        let Some(identifier) = parser.parse_indirect_object_id() else {
            return match parser.parse_object()? {
                ObjectVariant::CrossReferenceTable(table) => Ok(ParsedXrefSection {
                    kind: XrefSectionKind::Traditional,
                    table,
                }),
                _ => Err(XrefError::InvalidXrefAtOffset { offset }),
            };
        };
        let IndirectValue::Stream(header) = parser.parse_indirect_object_value(identifier)? else {
            return Err(XrefError::InvalidXrefAtOffset { offset });
        };
        let length = self.objects.length(&header)?;
        let body = parser.parse_stream_body(length)?;
        self.parse_stream_section(header, body, offset)
    }

    /// Decodes one parsed stream header and its body range as a cross-reference stream
    /// section.
    ///
    /// Stream filters and `/W`/`/Index` field interpretation belong to
    /// [`XrefObjects::read_xref_stream`]. Tagging the result as [`XrefSectionKind::Stream`] preserves the
    /// source-specific validation policy for recovery.
    ///
    /// # Errors
    ///
    /// Propagates stream decoding and malformed xref-stream dictionary or entry errors.
    fn parse_stream_section(
        &self,
        header: StreamHeader,
        body: Range<usize>,
        offset: usize,
    ) -> Result<ParsedXrefSection, XrefError> {
        let section = self
            .objects
            .read_xref_stream(header, body)?
            .ok_or(XrefError::InvalidXrefAtOffset { offset })?;
        Ok(ParsedXrefSection {
            kind: XrefSectionKind::Stream,
            table: CrossReferenceTable::new(section.entries?, section.trailer),
        })
    }

    /// Parses exactly first, then tries nearby sections and malformed row layouts.
    ///
    /// `declared_offset` counts from the detected document start.
    pub(crate) fn parse_section_with_recovery(
        &mut self,
        declared_offset: usize,
    ) -> Result<CrossReferenceTable, XrefError> {
        let declared_offset = declared_offset.saturating_add(self.document_start);
        match self.parse_section_at(declared_offset) {
            Ok(section) => Ok(self.repair_section(section, 0)),
            Err(original_error) => {
                self.section_recovery = self.section_recovery.max(SectionRecovery::InPlace);
                if let Ok(section) = self.parse_stream_section_recovering_length(declared_offset) {
                    return Ok(self.repair_section(section, 0));
                }
                if let Some(recovered_offset) = self.recover_section_offset(declared_offset) {
                    let section = self.parse_section_at(recovered_offset)?;
                    self.section_recovery = self.section_recovery.max(SectionRecovery::Relocated);
                    return Ok(
                        self.repair_section(section, declared_offset.abs_diff(recovered_offset))
                    );
                }

                self.parse_malformed_rows_at(declared_offset)
                    .map(|section| self.repair_section(section, 0))
                    .map_err(|_| original_error)
            }
        }
    }

    /// Parses the section a `/Prev` names, or records that its revision is missing.
    ///
    /// Offset zero holds the file header, never a section. It is not searched around, because
    /// the nearest section would be the oldest, hiding the revisions after it.
    pub(crate) fn parse_previous_section(
        &mut self,
        declared_offset: usize,
    ) -> Option<CrossReferenceTable> {
        let section = (declared_offset != 0)
            .then(|| self.parse_section_with_recovery(declared_offset).ok())
            .flatten();
        if section.is_none() {
            self.section_recovery = SectionRecovery::MissingRevision;
        }
        section
    }

    /// Parses an xref stream at exactly `offset` whose `/Length` is indirect or wrong.
    ///
    /// Xref stream dictionaries must hold direct values, and nothing can be resolved
    /// before the xref table exists, so an indirect length reads as absent and the stream
    /// body is located by an `endstream` search instead.
    fn parse_stream_section_recovering_length(
        &self,
        offset: usize,
    ) -> Result<ParsedXrefSection, XrefError> {
        let mut parser = self.parser.at_offset(offset)?;
        let identifier = parser
            .parse_indirect_object_id()
            .ok_or(XrefError::InvalidXrefAtOffset { offset })?;
        let IndirectValue::Stream(header) = parser.parse_indirect_object_value(identifier)? else {
            return Err(XrefError::InvalidXrefAtOffset { offset });
        };
        // A reference or a malformed value is no length: nothing can be resolved yet.
        let length = self.objects.length(&header).ok();
        let body = parser.recover_stream_body(length)?;
        self.parse_stream_section(header, body, offset)
    }

    /// Attempts to parse malformed xref rows at or near a declared offset.
    fn parse_malformed_rows_at(&mut self, offset: usize) -> Result<ParsedXrefSection, XrefError> {
        if offset > self.parser.input().len() {
            let recovered_offset = self
                .recover_malformed_offset(offset)
                .ok_or(XrefError::InvalidXrefAtOffset { offset })?;
            return self.parse_malformed_rows_at(recovered_offset);
        }

        let mut recovery = self
            .at_offset(offset)
            .map_err(|_| XrefError::InvalidXrefAtOffset { offset })?;
        recovery.parser.skip_whitespace_and_comments();
        recovery.skip_optional_xref_keyword();
        recovery.parse_malformed_rows()
    }

    /// Consumes `xref` when malformed-row recovery happens to begin at it.
    fn skip_optional_xref_keyword(&mut self) {
        if let Ok(mut probe) = self.parser.at_offset(self.parser.position())
            && probe.read_keyword(XREF_KEYWORD).is_ok()
        {
            self.parser = probe;
        }
    }

    /// Tries subsection-aware parsing before interpreting a flat row sequence.
    fn parse_malformed_rows(&mut self) -> Result<ParsedXrefSection, XrefError> {
        let start = self.parser.position();
        match self.parse_malformed_subsections() {
            Ok(section) => Ok(section),
            Err(_) => {
                self.parser = self.parser.at_offset(start)?;
                self.parse_malformed_entries()
            }
        }
    }

    /// Parses malformed subsection blocks using their declared object ranges.
    fn parse_malformed_subsections(&mut self) -> Result<ParsedXrefSection, XrefError> {
        let entries = self.parser.parse_cross_reference_subsections()?;
        self.finish_malformed_section(entries)
    }

    /// Parses a malformed table represented as an unnumbered flat row sequence.
    fn parse_malformed_entries(&mut self) -> Result<ParsedXrefSection, XrefError> {
        let mut entries = BTreeMap::new();
        let mut object_number = 0u32;

        while self.parser.next_is_number() {
            let entry = self.parser.parse_cross_reference_row()?.entry();
            let _ = entries.insert(object_number, entry);
            object_number = object_number.saturating_add(1);
        }

        self.finish_malformed_section(entries)
    }

    /// Reads the trailer and wraps recovered rows as a traditional section.
    fn finish_malformed_section(
        &mut self,
        entries: BTreeMap<u32, CrossReferenceEntryType>,
    ) -> Result<ParsedXrefSection, XrefError> {
        if entries.is_empty() {
            return Err(self.invalid_xref_error());
        }

        let trailer = self.parser.parse_trailer()?;
        Ok(ParsedXrefSection {
            kind: XrefSectionKind::Traditional,
            table: CrossReferenceTable::new(entries, trailer),
        })
    }

    /// Searches around a declared position for a strictly parseable xref section.
    fn recover_section_offset(&mut self, declared_offset: usize) -> Option<usize> {
        let input = self.parser.input();
        let search_start = declared_offset.saturating_sub(XREF_RECOVERY_WINDOW);
        let search_end = declared_offset
            .saturating_add(XREF_RECOVERY_WINDOW)
            .min(input.len());
        let mut candidates = HashSet::new();

        if let Some(haystack) = input.get(search_start..search_end) {
            for (relative_position, window) in haystack.windows(XREF_KEYWORD.len()).enumerate() {
                if window == XREF_KEYWORD
                    && let Some(candidate) = search_start.checked_add(relative_position)
                    && candidate != declared_offset
                {
                    let _ = candidates.insert(candidate);
                }
            }

            for candidate in search_start..search_end {
                if candidate != declared_offset
                    && self.parser.looks_like_indirect_object_header_at(candidate)
                {
                    let _ = candidates.insert(candidate);
                }
            }
        }

        if candidates.is_empty() || declared_offset > input.len() {
            for (candidate, window) in input.windows(XREF_KEYWORD.len()).enumerate() {
                if window != XREF_KEYWORD || candidate == declared_offset {
                    continue;
                }

                if self.parser.is_token_start_at(candidate) {
                    let _ = candidates.insert(candidate);
                }
            }
        }

        self.closest_valid_candidate(candidates, declared_offset)
    }

    /// Searches the file tail for malformed rows when the declared offset is shifted.
    fn recover_malformed_offset(&mut self, declared_offset: usize) -> Option<usize> {
        let input = self.parser.input();
        let search_start = input.len().saturating_sub(MALFORMED_XREF_SEARCH_WINDOW);
        let mut candidates = Vec::new();

        for candidate in search_start..input.len() {
            let Some(byte) = input.get(candidate).copied() else {
                continue;
            };
            if !byte.is_ascii_digit() {
                continue;
            }

            let starts_on_line_boundary = candidate == 0
                || candidate
                    .checked_sub(1)
                    .and_then(|index| input.get(index))
                    .is_some_and(|byte| is_pdf_whitespace(*byte));
            if starts_on_line_boundary && !self.looks_like_malformed_entry(candidate) {
                candidates.push(candidate);
            }
        }

        candidates.sort_by(|left, right| {
            left.abs_diff(declared_offset)
                .cmp(&right.abs_diff(declared_offset))
                .then_with(|| right.cmp(left))
        });

        let mut best_candidate = None;
        for candidate in candidates {
            let result = self.at_offset(candidate).and_then(|mut recovery| {
                recovery.parser.skip_whitespace_and_comments();
                recovery.parse_malformed_rows()
            });
            let Ok(section) = result else {
                continue;
            };

            let entry_count = section.table.entries.len();
            if entry_count == 0 {
                continue;
            }
            let has_valid_root = section.table.indexes_catalog();

            match best_candidate {
                Some((_, best_entry_count, best_has_valid_root))
                    if (best_has_valid_root && !has_valid_root)
                        || (best_has_valid_root == has_valid_root
                            && best_entry_count >= entry_count) => {}
                _ => best_candidate = Some((candidate, entry_count, has_valid_root)),
            }
        }

        best_candidate.map(|(candidate, _, _)| candidate)
    }

    /// Selects the nearest candidate that succeeds through the strict parser.
    fn closest_valid_candidate(
        &self,
        candidates: HashSet<usize>,
        declared_offset: usize,
    ) -> Option<usize> {
        let mut candidates: Vec<_> = candidates.into_iter().collect();
        candidates.sort_by(|left, right| {
            left.abs_diff(declared_offset)
                .cmp(&right.abs_diff(declared_offset))
                .then_with(|| right.cmp(left))
        });

        candidates
            .into_iter()
            .find(|candidate| self.parse_section_at(*candidate).is_ok())
    }

    /// Checks whether `offset` starts a complete whitespace-terminated xref row.
    fn looks_like_malformed_entry(&self, offset: usize) -> bool {
        let Ok(mut recovery) = self.at_offset(offset) else {
            return false;
        };
        recovery.parser.skip_whitespace();
        recovery.parser.parse_cross_reference_row().is_ok()
            && recovery
                .parser
                .remaining_input()
                .first()
                .copied()
                .is_some_and(is_pdf_whitespace)
    }

    /// Repairs normal entries according to the syntax of their source section.
    fn repair_section(
        &self,
        mut section: ParsedXrefSection,
        offset_adjustment: usize,
    ) -> CrossReferenceTable {
        let policy = match section.kind {
            XrefSectionKind::Traditional => OffsetRepairPolicy::traditional(offset_adjustment),
            XrefSectionKind::Stream => OffsetRepairPolicy::stream(),
        };
        self.repair_offsets(&mut section.table, policy);
        section.table
    }

    /// Rechecks and repairs every normal object offset against the source bytes, turning
    /// offsets that count from the document start into file positions.
    fn repair_offsets(&self, table: &mut CrossReferenceTable, policy: OffsetRepairPolicy) {
        let mut invalid_entries = Vec::new();
        // Built on first use so well-formed tables never pay for a whole-file scan.
        let latest_offsets = OnceCell::new();

        for (&object_number, entry) in &mut table.entries {
            let CrossReferenceEntryType::Normal {
                byte_offset,
                generation_number,
            } = entry
            else {
                continue;
            };

            if *byte_offset == 0 {
                continue;
            }

            let declared_offset = byte_offset.saturating_add(self.document_start);
            let generation_number = *generation_number;
            let recovered_offset = self
                .is_indirect_object_at(declared_offset, object_number, generation_number)
                .then_some(declared_offset)
                .or_else(|| {
                    declared_offset
                        .checked_sub(policy.adjustment)
                        .filter(|offset| {
                            self.is_indirect_object_at(*offset, object_number, generation_number)
                        })
                })
                .or_else(|| {
                    self.nearby_indirect_object_offset(
                        object_number,
                        generation_number,
                        declared_offset,
                        policy.search_radius,
                    )
                })
                .or_else(|| {
                    policy
                        .fall_back_to_latest_match
                        .then(|| {
                            latest_offsets
                                .get_or_init(|| self.latest_indirect_object_offsets())
                                .get(&ObjectId {
                                    number: object_number,
                                    generation: generation_number,
                                })
                                .copied()
                        })
                        .flatten()
                });

            match recovered_offset {
                Some(offset) => {
                    *entry = CrossReferenceEntryType::new_normal(offset, generation_number)
                }
                None => invalid_entries.push(object_number),
            }
        }

        for object_number in invalid_entries {
            let _ = table.entries.remove(&object_number);
        }
    }

    /// Searches near a declared offset for the matching object header.
    fn nearby_indirect_object_offset(
        &self,
        object_number: u32,
        generation_number: u16,
        declared_offset: usize,
        search_radius: usize,
    ) -> Option<usize> {
        let search_start = declared_offset.saturating_sub(search_radius);
        let search_end = declared_offset
            .saturating_add(search_radius)
            .saturating_add(1)
            .min(self.parser.input().len());

        (search_start..search_end)
            .filter(|offset| self.is_indirect_object_at(*offset, object_number, generation_number))
            .min_by(|left, right| {
                left.abs_diff(declared_offset)
                    .cmp(&right.abs_diff(declared_offset))
                    .then_with(|| right.cmp(left))
            })
    }

    /// Indexes the newest declaration offset of every indirect object header in the file.
    ///
    /// Probing every byte once and letting later offsets replace earlier ones finds the
    /// same match as a reverse search per object, but costs one pass for the whole table
    /// instead of one pass per unrepairable entry.
    fn latest_indirect_object_offsets(&self) -> HashMap<ObjectId, usize> {
        (0..self.parser.input().len())
            .filter_map(|offset| {
                self.parser
                    .parse_indirect_object_id_at(offset)
                    .map(|identifier| (identifier, offset))
            })
            .collect()
    }

    /// Checks for the requested indirect object declaration at one byte offset.
    fn is_indirect_object_at(
        &self,
        offset: usize,
        object_number: u32,
        generation_number: u16,
    ) -> bool {
        self.parser
            .matches_indirect_object_header_at(offset, object_number, generation_number)
    }

    /// Returns whether the table's `/Root` reaches an object that can be the catalog.
    ///
    /// Beyond [`CrossReferenceTable::indexes_catalog`], a `/Root` stored at a byte offset
    /// is parsed there and must be a dictionary with `/Pages` or `/Type /Catalog`. An
    /// appended revision whose
    /// table describes another file can name an unrelated object, such as the document
    /// information dictionary, and offset repair then finds that object's header. A value
    /// that does not parse is left to object loading, and a member of an object stream
    /// cannot be inspected before the table exists, so both are accepted.
    fn roots_catalog(&self, table: &CrossReferenceTable) -> bool {
        if !table.indexes_catalog() {
            return false;
        }
        let Some(ObjectVariant::Reference(root)) = table.trailer.dictionary.get(b"Root") else {
            return true;
        };
        let Some(CrossReferenceEntryType::Normal { byte_offset, .. }) =
            table.entries.get(&root.number)
        else {
            return true;
        };
        let Ok(mut probe) = self.parser.at_offset(*byte_offset) else {
            return true;
        };
        let Some(identifier) = probe.parse_indirect_object_id() else {
            return true;
        };
        match probe.parse_indirect_object_value(identifier) {
            Ok(IndirectValue::Object(ObjectVariant::Dictionary(catalog))) => {
                catalog.get(b"Pages").is_some() || self.objects.has_type(&catalog, b"Catalog")
            }
            Ok(_) => false,
            Err(_) => true,
        }
    }

    /// Rejects a merged table that disagrees with the source bytes or cannot be used.
    ///
    /// Every normal entry must still name the indirect object it claims. Beyond that, the
    /// table must reach the document catalog: a syntactically valid section can be empty,
    /// omit `/Root`'s object entirely, or name an object that is no catalog, and accepting
    /// it would yield an index that cannot load a single page. Rejecting it here lets the
    /// caller try an older revision or fall back to linear object reconstruction instead.
    pub(crate) fn validate(
        &self,
        table: CrossReferenceTable,
        xref_offset: usize,
    ) -> Result<CrossReferenceTable, XrefError> {
        let is_valid = self.roots_catalog(&table)
            && table.entries.iter().all(|(&object_number, entry)| {
                let CrossReferenceEntryType::Normal {
                    byte_offset,
                    generation_number,
                } = entry
                else {
                    return true;
                };

                *byte_offset == 0
                    || self.is_indirect_object_at(*byte_offset, object_number, *generation_number)
            });

        if is_valid {
            Ok(table)
        } else {
            Err(XrefError::InvalidXrefAtOffset {
                offset: xref_offset,
            })
        }
    }

    /// Adds the objects a linear scan finds to a table whose sections were relocated.
    ///
    /// A section found only by searching near a wrong declared offset can belong to
    /// another revision and omit objects the file declares, so each object number the
    /// table lacks is taken from the scan. Declared entries always stand, and a table
    /// whose sections were all found where declared is returned unchanged.
    pub(crate) fn fill_relocated_gaps(&self, table: CrossReferenceTable) -> CrossReferenceTable {
        if self.section_recovery != SectionRecovery::Relocated {
            return table;
        }
        self.fill_from_scan(table)
    }

    /// Adds the objects a linear scan finds to a table whose chain lost older revisions.
    ///
    /// The newer sections stand, and every object they do not declare takes its newest
    /// declaration in the file. Other tables are returned unchanged.
    pub(crate) fn fill_missing_revisions(&self, table: CrossReferenceTable) -> CrossReferenceTable {
        if self.section_recovery != SectionRecovery::MissingRevision {
            return table;
        }
        self.fill_from_scan(table)
    }

    /// Adds each object number `table` lacks from a linear scan of the file.
    fn fill_from_scan(&self, mut table: CrossReferenceTable) -> CrossReferenceTable {
        let Ok(scanned) = LinearObjectScanner::new(&self.parser, self.objects).index() else {
            return table;
        };
        for (object_number, entry) in scanned.entries {
            let _ = table.entries.entry(object_number).or_insert(entry);
        }
        table
    }

    /// Creates an invalid-xref error at the recovery cursor's current position.
    fn invalid_xref_error(&self) -> XrefError {
        XrefError::InvalidXrefAtOffset {
            offset: self.parser.position(),
        }
    }
}

#[cfg(test)]
mod tests {
    use bytes::Bytes;
    use pdf_object_reader::cross_reference_table::CrossReferenceEntryType;

    use super::*;
    use crate::xref_builder::XrefBuilder;

    /// Formats one textual xref row for recovery tests.
    fn format_xref_entry(offset: usize, generation: usize, status: char) -> Vec<u8> {
        format!("{offset:010} {generation:05} {status} \n").into_bytes()
    }

    /// Verifies a revision whose `/Root` names a non-catalog object yields to an older one.
    #[test]
    fn root_naming_a_non_catalog_object_falls_back_to_older_revision() {
        let mut data = b"%PDF-1.5\n".to_vec();
        let mut offsets = Vec::new();
        for body in [
            "<< /Producer (x) >>",
            "<< /Type /Catalog /Pages 3 0 R >>",
            "<< /Type /Pages /Kids [] /Count 0 >>",
        ] {
            offsets.push(data.len());
            let number = offsets.len();
            data.extend_from_slice(format!("{number} 0 obj\n{body}\nendobj\n").as_bytes());
        }
        let original = data.len();
        data.extend_from_slice(b"xref\n0 4\n");
        data.extend_from_slice(&format_xref_entry(0, 65_535, 'f'));
        for offset in &offsets {
            data.extend_from_slice(&format_xref_entry(*offset, 0, 'n'));
        }
        data.extend_from_slice(
            format!(
                "trailer\n<< /Size 4 /Root 2 0 R /Info 1 0 R >>\nstartxref\n{original}\n%%EOF\n"
            )
            .as_bytes(),
        );
        let update = data.len();
        data.extend_from_slice(b"xref\n0 0\n");
        data.extend_from_slice(
            format!(
                "trailer\n<< /Size 4 /Root 1 0 R /Prev {original} >>\nstartxref\n{update}\n%%EOF\n"
            )
            .as_bytes(),
        );

        let table = XrefBuilder::new(&Bytes::from(data)).build().unwrap();

        assert_eq!(
            table.trailer.dictionary.get(b"Root"),
            Some(&ObjectVariant::Reference(ObjectId::new(2, 0)))
        );
    }

    #[test]
    fn malformed_entry_probe_parses_valid_entry() {
        let mut data = format_xref_entry(12, 34, 'n');
        data.extend_from_slice(b"trailer");
        let data = Bytes::from(data);
        let parser = PdfParser::from(data.as_ref());
        let objects = XrefObjects::new(&data);
        let mut recovery = XrefRecovery::new(&parser, &objects);

        let entry = recovery.parser.parse_cross_reference_row().unwrap().entry();

        assert_eq!(entry, CrossReferenceEntryType::new_normal(12, 34));
        assert!(matches!(
            recovery.parser.remaining_input().first().copied(),
            Some(b' ') | Some(b'\n')
        ));
    }

    #[test]
    fn malformed_entry_detection_requires_terminator() {
        let data = Bytes::from(format_xref_entry(12, 34, 'n'));
        let parser = PdfParser::from(data.as_ref());
        let objects = XrefObjects::new(&data);
        let recovery = XrefRecovery::new(&parser, &objects);
        assert!(recovery.looks_like_malformed_entry(0));

        let truncated = b"0000000012 00034 n".to_vec();
        let parser = PdfParser::from(truncated.as_slice());
        let recovery = XrefRecovery::new(&parser, &objects);

        assert!(!recovery.looks_like_malformed_entry(0));
        assert_eq!(recovery.parser.position(), 0);
    }
}
