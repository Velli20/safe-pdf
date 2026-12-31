//! The part of a file that a signature covers.

use std::ops::Range;

use pdf_document::document_revision::DocumentRevision;
use pdf_object_reader::{
    EmptySource, ObjectReader, dictionary::Dictionary, object_id::ObjectId,
    object_variant::ObjectVariant,
};
use pdf_parser::{indirect_object::IndirectValue, parser::PdfParser};
use thiserror::Error;

use crate::signature_dictionary::SignatureDictionary;

/// The end of a file, or of a revision of it.
pub(crate) const END_MARKER: &[u8] = b"%%EOF";

/// A signature does not cover a whole revision of the document other than itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum CoverageError {
    /// The ranges are missing, overlap, are empty or are out of order.
    #[error("the signed ranges are not valid")]
    InvalidRanges,
    /// The ranges do not begin at the start of the file.
    #[error("the start of the file is not signed")]
    UnsignedStart,
    /// The ranges reach beyond the end of the file.
    #[error("the file ends before the signed ranges do")]
    Truncated,
    /// What the ranges leave out is not exactly the signature itself.
    #[error("something other than the signature is left out")]
    UnsignedGap,
    /// The ranges end within a revision.
    #[error("the end of the signed revision is not signed")]
    UnsignedEnd,
}

/// The ranges that a signature covers, which surround the signature.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SignedBytes {
    /// The signature, with the angle brackets around its digits.
    gap: Range<usize>,
    /// The end of the signed part.
    pub(crate) end: usize,
}

impl SignedBytes {
    /// Reads the ranges that `signature` states for the file `file`.
    ///
    /// # Errors
    /// Fails when they are not those of a signature over everything up to the end of a revision.
    pub(crate) fn read(
        signature: &SignatureDictionary,
        file: &[u8],
    ) -> Result<Self, CoverageError> {
        let [start, first_len, second_start, second_len] = signature.byte_range.as_slice() else {
            return Err(CoverageError::InvalidRanges);
        };
        if *start != 0 {
            return Err(CoverageError::UnsignedStart);
        }
        let position = |number: &i64| {
            usize::try_from(*number)
                .ok()
                .filter(|number| *number > 0)
                .ok_or(CoverageError::InvalidRanges)
        };
        let gap = position(first_len)?..position(second_start)?;
        let end = gap.end.checked_add(position(second_len)?);
        let end = end.ok_or(CoverageError::InvalidRanges)?;
        if gap.start >= gap.end {
            return Err(CoverageError::InvalidRanges);
        }
        let signed = file.get(..end).ok_or(CoverageError::Truncated)?;
        if !signed.trim_ascii_end().ends_with(END_MARKER) {
            return Err(CoverageError::UnsignedEnd);
        }
        let ranges = Self { gap, end };
        if ranges.contents(file).as_deref() != Some(&signature.contents) {
            return Err(CoverageError::UnsignedGap);
        }
        Ok(ranges)
    }

    /// The signed parts of `file`.
    pub(crate) fn of<'a>(&self, file: &'a [u8]) -> [&'a [u8]; 2] {
        let before = file.get(..self.gap.start).unwrap_or_default();
        let after = file.get(self.gap.end..self.end).unwrap_or_default();
        [before, after]
    }

    /// The bytes that the gap in `file` has the digits of; `None` when there is anything else
    /// in it.
    fn contents(&self, file: &[u8]) -> Option<Vec<u8>> {
        let digits = file.get(self.gap.clone())?;
        let digits = digits.strip_prefix(b"<")?.strip_suffix(b">")?;
        let (pairs, []) = digits.as_chunks::<2>() else {
            return None;
        };
        let digit = |digit: u8| char::from(digit).to_digit(16);
        pairs
            .iter()
            .map(|[high, low]| {
                let byte = digit(*high)?.checked_shl(4)? | digit(*low)?;
                u8::try_from(byte).ok()
            })
            .collect()
    }

    /// Checks that the gap is the `/Contents` of the signature at `place` in `revision`, which
    /// is the signed part of `file`.
    ///
    /// Digits that merely look like the signature could be anywhere, while the signature that is
    /// shown is not covered. So this changes one digit, and that has to change the signature and
    /// nothing else in it.
    ///
    /// # Errors
    /// Fails when it is something else.
    pub(crate) fn check_place(
        &self,
        file: &[u8],
        revision: &DocumentRevision,
        place: SignaturePlace,
    ) -> Result<(), CoverageError> {
        self.is_at(file, revision, place)
            .filter(|is_there| *is_there)
            .map(|_| ())
            .ok_or(CoverageError::UnsignedGap)
    }

    /// Whether the gap is the signature at `place`; `None` when nothing can be read there.
    fn is_at(
        &self,
        file: &[u8],
        revision: &DocumentRevision,
        place: SignaturePlace,
    ) -> Option<bool> {
        let start = revision.object_offset(place.object.number)?;
        let object = file.get(start..self.end)?;
        let first_digit = self.gap.start.checked_add(1)?.checked_sub(start)?;
        let mut altered = object.to_vec();
        let digit = altered.get_mut(first_digit)?;
        *digit = if *digit == b'0' { b'1' } else { b'0' };

        let mut before = place.read(object)?;
        let mut after = place.read(&altered)?;
        let contents = before.take(b"Contents")?;
        let is_changed = after.take(b"Contents")? != contents;
        let contents: Vec<u8> = Contents(&contents).bytes()?;
        Some(is_changed && before == after && self.contents(file)? == contents)
    }
}

/// The object of a `/Contents` entry.
struct Contents<'a>(&'a ObjectVariant);

impl Contents<'_> {
    /// The bytes of the string.
    fn bytes(&self) -> Option<Vec<u8>> {
        let bytes: std::sync::Arc<[u8]> = ObjectReader::new(EmptySource).read(self.0).ok()?;
        Some(bytes.to_vec())
    }
}

/// Where a signature dictionary is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct SignaturePlace {
    /// The object holding it.
    pub(crate) object: ObjectId,
    /// Whether that object is the signature field, with the signature as its value, instead of
    /// the signature.
    pub(crate) is_in_field: bool,
}

impl SignaturePlace {
    /// Reads the signature dictionary from the object at the start of `input`, as it is in the
    /// file. References are not followed, and nothing is decrypted.
    fn read(self, input: &[u8]) -> Option<Dictionary> {
        let mut parser = PdfParser::from(input);
        let id = parser.parse_indirect_object_id()?;
        if id.number != self.object.number {
            return None;
        }
        let IndirectValue::Object(object) = parser.parse_indirect_object_value(id).ok()? else {
            return None;
        };
        let reader = ObjectReader::new(EmptySource);
        let dictionary: Dictionary = reader.read(&object).ok()?;
        if !self.is_in_field {
            return Some(dictionary);
        }
        reader.lenient(&dictionary, b"V")
    }
}
