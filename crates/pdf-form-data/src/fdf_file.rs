//! The objects of an FDF file.

use std::{collections::BTreeMap, convert::Infallible};

use bytes::Bytes;
use pdf_object_reader::{
    ObjectReader, ObjectSource, dictionary::Dictionary, object_id::ObjectId,
    object_variant::ObjectVariant, pdf_object::PdfObject,
};
use pdf_parser::{indirect_object::IndirectValue, parser::PdfParser};

use crate::error::{FormDataError, FormDataResult};

/// How an FDF file starts.
pub(crate) const FDF_HEADER: &[u8] = b"%FDF-";
/// The keyword before the trailer.
const TRAILER_KEYWORD: &[u8] = b"trailer";

/// The objects of a file, by their numbers.
#[derive(Default)]
pub(crate) struct FdfObjects {
    /// The objects.
    objects: BTreeMap<u32, ObjectVariant>,
}

impl ObjectSource for FdfObjects {
    type Error = Infallible;

    fn read_object(&self, id: ObjectId) -> Result<Option<PdfObject>, Self::Error> {
        Ok(self.objects.get(&id.number).cloned().map(PdfObject::new))
    }
}

/// An FDF file whose objects were found one after the other. A cross-reference table is
/// optional in one, and not used. Encoded streams count as missing.
pub(crate) struct FdfFile {
    /// Reads the objects.
    pub(crate) reader: ObjectReader<FdfObjects>,
    /// The entries of the trailer.
    pub(crate) trailer: Dictionary,
}

impl FdfFile {
    /// Finds the objects of `file`.
    ///
    /// # Errors
    /// Fails when one is damaged, there is no trailer, or the file is encrypted.
    pub(crate) fn parse(file: &[u8]) -> FormDataResult<Self> {
        let mut header = file.windows(FDF_HEADER.len());
        let start = header.position(|start| start == FDF_HEADER);
        let start = start.ok_or(FormDataError::UnknownFormat)?;
        let file = file.get(start..).unwrap_or_default();
        let input = Bytes::copy_from_slice(file);

        let mut parser = PdfParser::from(file);
        let mut objects = FdfObjects::default();
        parser.skip_whitespace_and_all_comments();
        while let Some(id) = parser.parse_indirect_object_id() {
            let object = match parser.parse_indirect_object_value(id)? {
                IndirectValue::Object(object) => object,
                IndirectValue::Stream(header) => {
                    let length = match header.length() {
                        Some(ObjectVariant::Integer(length)) => usize::try_from(*length).ok(),
                        _ => None,
                    };
                    let body = parser.recover_stream_body(length)?;
                    if header.dictionary().get(b"Filter").is_some() {
                        ObjectVariant::Null
                    } else {
                        header.into_stream_in(&input, body)?
                    }
                }
            };
            objects.objects.insert(id.number, object);
            parser.skip_whitespace_and_all_comments();
        }

        // Only a cross-reference table can be between the objects and the trailer.
        let rest = parser.remaining_input();
        let trailer = rest
            .windows(TRAILER_KEYWORD.len())
            .position(|start| start == TRAILER_KEYWORD)
            .and_then(|start| rest.get(start.saturating_add(TRAILER_KEYWORD.len())..))
            .ok_or(FormDataError::UnknownFormat)?;
        let mut parser = PdfParser::from(trailer);
        parser.skip_whitespace_and_all_comments();
        let trailer = parser.parse_dictionary()?;
        if trailer.get(b"Encrypt").is_some() {
            return Err(FormDataError::Encrypted);
        }
        Ok(Self {
            reader: ObjectReader::new(objects),
            trailer,
        })
    }
}
