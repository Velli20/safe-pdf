//! Signatures that earlier revisions of a file have and the newest does not.

use std::collections::BTreeSet;

use pdf_document::{document_origin::DocumentOrigin, document_revision::DocumentRevision};
use pdf_object_reader::{EmptySource, ObjectReader};
use pdf_parser::parser::PdfParser;

use crate::{
    document_state::DocumentState,
    form_nodes::FormNodes,
    modification_policy::ModificationPolicy,
    signature_field::SignatureField,
    signature_validation::SignatureRemoval,
    signed_bytes::{END_MARKER, SignedBytes},
};

/// The name before the ranges that a signature covers. It is never compressed or encrypted.
const RANGE_NAME: &[u8] = b"/ByteRange";

/// The most bytes that the ranges take with the spaces in them.
const LONGEST_RANGE: usize = 256;

/// The most white space that is expected after the end marker of a revision.
const LONGEST_END: usize = 64;

/// The most revisions that are read, and the most signatures that are reported.
const LIMIT: usize = 64;

/// A signature that is not in the newest revision.
pub(crate) struct EarlierSignature {
    /// The field that held it.
    pub(crate) field: SignatureField,
    /// The changes that it permitted.
    pub(crate) policy: ModificationPolicy,
    /// What became of it.
    pub(crate) removal: SignatureRemoval,
}

/// The signatures that were removed from a file.
#[derive(Default)]
pub(crate) struct SignatureHistory {
    /// The signatures, from the first to the last one.
    pub(crate) removed: Vec<EarlierSignature>,
    /// Whether some revisions or signatures were left out because there are too many.
    pub(crate) is_cut_off: bool,
}

impl SignatureHistory {
    /// Finds the signatures of `file` that are not among `current`, those of the revision
    /// `newest`.
    pub(crate) fn read(
        file: &DocumentOrigin,
        newest: &DocumentRevision,
        current: &[SignatureField],
    ) -> Self {
        let ends = RevisionEnds::find(file.bytes()).ends;
        let mut history = Self {
            is_cut_off: ends.len() > LIMIT,
            ..Self::default()
        };
        if ends.is_empty() {
            return history;
        }
        let newest = NewestForm::new(newest, current);
        for end in ends.into_iter().take(LIMIT) {
            // What only looks like the end of a revision cannot be read as one.
            if let Ok(revision) = DocumentRevision::read(file, end) {
                history.add_removed(file.bytes(), &revision, &newest);
            }
        }
        history
    }

    /// Adds the signatures of `revision` that are neither in `newest` nor known already.
    fn add_removed(&mut self, file: &[u8], revision: &DocumentRevision, newest: &NewestForm<'_>) {
        let mut fields = SignatureField::list(&DocumentState::from(revision));
        let policies: Vec<_> = fields.iter().map(|field| field.policy(&fields)).collect();
        for (field, policy) in fields.drain(..).zip(policies) {
            if field.signature.is_err() {
                // Without a container it never was a signature.
                continue;
            }
            let known = self.removed.iter().map(|earlier| &earlier.field);
            if newest
                .signatures
                .iter()
                .chain(known)
                .any(|other| other.has_signature_of(&field))
            {
                continue;
            }
            // A file within this one can look like a damaged revision of it.
            if !revision.is_intact && !field.is_signed_in(file, revision) {
                continue;
            }
            if self.removed.len() >= LIMIT {
                self.is_cut_off = true;
                return;
            }
            self.removed.push(EarlierSignature {
                removal: newest.removal_of(&field),
                field,
                policy,
            });
        }
    }
}

/// The form of the newest revision.
struct NewestForm<'a> {
    /// The signatures.
    signatures: &'a [SignatureField],
    /// The names of all fields.
    names: BTreeSet<String>,
    /// Whether there is a form.
    is_present: bool,
}

impl<'a> NewestForm<'a> {
    /// Reads the form of `revision`, which has the signatures `signatures`.
    fn new(revision: &DocumentRevision, signatures: &'a [SignatureField]) -> Self {
        let state = DocumentState::from(revision);
        let nodes = FormNodes::read(&state).nodes.into_values();
        Self {
            signatures,
            names: nodes.map(|node| node.name).collect(),
            is_present: state.catalog().get(b"AcroForm").is_some(),
        }
    }

    /// What became of the signature that `field` held.
    fn removal_of(&self, field: &SignatureField) -> SignatureRemoval {
        if !self.is_present {
            return SignatureRemoval::FormRemoved;
        }
        if !self.names.contains(&field.name) {
            return SignatureRemoval::FieldRemoved;
        }
        if self.signatures.iter().any(|other| other.name == field.name) {
            return SignatureRemoval::Replaced;
        }
        SignatureRemoval::Cleared
    }
}

impl SignatureField {
    /// Whether this holds the same signature as `other`, which is not so when one of them
    /// cannot be read.
    fn has_signature_of(&self, other: &Self) -> bool {
        let (Ok(own), Ok(other)) = (&self.signature, &other.signature) else {
            return false;
        };
        own.byte_range == other.byte_range && own.contents == other.contents
    }

    /// Whether the signature covers `revision` of `file`.
    fn is_signed_in(&self, file: &[u8], revision: &DocumentRevision) -> bool {
        let Ok(signature) = &self.signature else {
            return false;
        };
        SignedBytes::read(signature, file)
            .and_then(|bytes| bytes.check_place(file, revision, self.place))
            .is_ok()
    }
}

/// Where the revisions of a file that added a signature end, other than the newest.
///
/// Those are found by the ranges in the file, so files with many revisions but few signatures
/// take little time. A signature states where its revision ends. As that can be altered, the
/// next end marker counts too.
struct RevisionEnds {
    /// The ends of the markers.
    ends: BTreeSet<usize>,
}

impl RevisionEnds {
    /// Finds the revisions in `file`.
    fn find(file: &[u8]) -> Self {
        let mut found = Self {
            ends: BTreeSet::new(),
        };
        let mut next_end = Some(0);
        for (start, _) in Self::positions(file, 0, RANGE_NAME) {
            found.ends.extend(Self::stated_end(file, start));
            if next_end.is_some_and(|end| end <= start) {
                next_end = Self::positions(file, start, END_MARKER)
                    .map(|(_, end)| end)
                    .next();
            }
            found.ends.extend(next_end);
        }
        // Ends with nothing but white space after them are those of the newest revision.
        let len = file.trim_ascii_end().len();
        found.ends.retain(|end| *end < len);
        found
    }

    /// Where `text` occurs in `file` from `from` on, as pairs of its start and end.
    fn positions<'a>(
        file: &'a [u8],
        from: usize,
        text: &'a [u8],
    ) -> impl Iterator<Item = (usize, usize)> + 'a {
        let windows = file.windows(text.len()).enumerate().skip(from);
        windows
            .filter(move |(_, window)| *window == text)
            .map(|(start, window)| (start, start.saturating_add(window.len())))
    }

    /// The end of the marker at the end of the ranges whose name is at `start`.
    fn stated_end(file: &[u8], start: usize) -> Option<usize> {
        let name_end = start.checked_add(RANGE_NAME.len())?;
        let rest = file.get(name_end..)?;
        let rest = rest.get(..LONGEST_RANGE).unwrap_or(rest);
        let ranges = PdfParser::from(rest).parse_object().ok()?;
        let ranges: Vec<i64> = ObjectReader::new(EmptySource).read(&ranges).ok()?;
        let [_, _, second_start, second_len] = ranges.as_slice() else {
            return None;
        };
        let end = usize::try_from(second_start.checked_add(*second_len)?).ok()?;
        let tail_start = end.saturating_sub(LONGEST_END);
        let tail = file.get(tail_start..end)?.trim_ascii_end();
        tail.ends_with(END_MARKER)
            .then(|| tail_start.saturating_add(tail.len()))
    }
}
