//! PDF syntax for objects.

use std::{fmt, io::Write, ops::Range};

use num_traits::Float;
use pdf_object_reader::{
    dictionary::Dictionary, object_id::ObjectId, object_variant::ObjectVariant,
    pdf_string::PdfString, stream::StreamObject, string_kind::StringKind,
};
use pdf_tokenizer::character_class::is_pdf_regular_character;

use crate::{
    error::{WriteError, WriteResult},
    object_write_error::ObjectWriteError,
    signature_placeholder::{BYTE_RANGE_LEN, SignaturePlaceholder},
};

/// Writes objects in PDF syntax: the inverse of the parser.
pub(crate) struct ObjectSerializer<'a> {
    /// The bytes written so far.
    output: &'a mut Vec<u8>,
}

impl<'a> ObjectSerializer<'a> {
    /// Creates a serializer appending to `output`.
    pub(crate) fn new(output: &'a mut Vec<u8>) -> Self {
        Self { output }
    }

    /// Writes `object` between `n g obj` and `endobj`.
    ///
    /// # Errors
    /// Fails for a value PDF cannot represent.
    pub(crate) fn write_indirect_object(
        &mut self,
        id: ObjectId,
        object: &ObjectVariant,
    ) -> WriteResult<()> {
        writeln!(self.output, "{} {} obj", id.number, id.generation)?;
        self.write_object(object)?;
        self.output.extend_from_slice(b"\nendobj\n");
        Ok(())
    }

    /// Writes the signature dictionary `dictionary` as an indirect object, and adds
    /// `/ByteRange` and a `/Contents` of `reserved_len` zero bytes. Returns where in the
    /// output they are.
    ///
    /// # Errors
    /// Fails for a value PDF cannot represent.
    pub(crate) fn write_signature(
        &mut self,
        id: ObjectId,
        dictionary: &Dictionary,
        reserved_len: usize,
    ) -> WriteResult<SignaturePlaceholder> {
        writeln!(self.output, "{} {} obj", id.number, id.generation)?;
        self.output.extend_from_slice(b"<<");
        self.write_entries(dictionary.iter())?;
        self.write_name(b"ByteRange")?;
        let byte_range = self.fill(b' ', BYTE_RANGE_LEN)?;
        self.write_name(b"Contents")?;
        self.output.push(b'<');
        let digits_len = reserved_len
            .checked_mul(2)
            .ok_or(WriteError::FileTooLarge)?;
        let digits = self.fill(b'0', digits_len)?;
        self.output.extend_from_slice(b">>>\nendobj\n");
        Ok(SignaturePlaceholder { byte_range, digits })
    }

    /// Writes `len` times `byte` and returns where.
    fn fill(&mut self, byte: u8, len: usize) -> WriteResult<Range<usize>> {
        let start = self.output.len();
        let end = start.checked_add(len).ok_or(WriteError::FileTooLarge)?;
        self.output.resize(end, byte);
        Ok(start..end)
    }

    /// Writes a direct object, separated from the preceding token where syntax needs it.
    ///
    /// # Errors
    /// Fails for a non-finite number, and for the trailer, cross-reference and end-of-file
    /// variants, which are file structure rather than objects.
    pub(crate) fn write_object(&mut self, object: &ObjectVariant) -> WriteResult<()> {
        match object {
            ObjectVariant::Null => self.write_token(format_args!("null")),
            ObjectVariant::Boolean(value) => self.write_token(format_args!("{value}")),
            ObjectVariant::Integer(value) => self.write_token(format_args!("{value}")),
            ObjectVariant::Real(value) => self.write_real(*value),
            ObjectVariant::Reference(id) => {
                self.write_token(format_args!("{} {} R", id.number, id.generation))
            }
            ObjectVariant::String(string) => self.write_string(string),
            ObjectVariant::Array(array) => {
                self.output.push(b'[');
                for value in array {
                    self.write_object(value)?;
                }
                self.output.push(b']');
                Ok(())
            }
            ObjectVariant::Dictionary(dictionary) => self.write_dictionary(dictionary),
            ObjectVariant::Stream(stream) => self.write_stream(stream),
            ObjectVariant::Trailer(_)
            | ObjectVariant::CrossReferenceTable(_)
            | ObjectVariant::EndOfFile => Err(WriteError::NotAnObject(object.kind())),
        }
    }

    /// Ends the line, to separate one operator from the next.
    pub(crate) fn end_line(&mut self) {
        self.output.push(b'\n');
    }

    /// Writes a number, keyword or reference, which needs a space after another one.
    pub(crate) fn write_token(&mut self, token: fmt::Arguments<'_>) -> WriteResult<()> {
        if self
            .output
            .last()
            .is_some_and(|byte| is_pdf_regular_character(*byte))
        {
            self.output.push(b' ');
        }
        self.output.write_fmt(token)?;
        Ok(())
    }

    /// Writes a real number in its shortest decimal form; PDF has no exponents.
    pub(crate) fn write_real(&mut self, value: impl Float + fmt::Display) -> WriteResult<()> {
        if !value.is_finite() {
            return Err(ObjectWriteError::NonFiniteNumber.into());
        }
        // Negative zero equals zero, and is written without its sign.
        if value.is_zero() {
            return self.write_token(format_args!("0"));
        }
        self.write_token(format_args!("{value}"))
    }

    /// Writes a dictionary.
    ///
    /// # Errors
    /// Fails when one of its values cannot be written.
    pub(crate) fn write_dictionary(&mut self, dictionary: &Dictionary) -> WriteResult<()> {
        self.output.extend_from_slice(b"<<");
        self.write_entries(dictionary.iter())?;
        self.output.extend_from_slice(b">>");
        Ok(())
    }

    /// Writes the names and values of `entries`.
    fn write_entries<'object>(
        &mut self,
        entries: impl Iterator<Item = (&'object [u8], &'object ObjectVariant)>,
    ) -> WriteResult<()> {
        for (key, value) in entries {
            self.write_name(key)?;
            self.write_object(value)?;
        }
        Ok(())
    }

    /// Writes a name, literal string or hexadecimal string with the escapes it needs.
    fn write_string(&mut self, string: &PdfString) -> WriteResult<()> {
        match string.kind() {
            StringKind::Name => self.write_name(string.as_bytes()),
            StringKind::Literal => {
                self.write_literal_string(string.as_bytes());
                Ok(())
            }
            StringKind::Hexadecimal => self.write_hexadecimal_string(string.as_bytes()),
        }
    }

    /// Writes a name, with `#xx` for each byte that cannot stand for itself.
    pub(crate) fn write_name(&mut self, name: &[u8]) -> WriteResult<()> {
        self.output.push(b'/');
        for &byte in name {
            if byte.is_ascii_graphic() && byte != b'#' && is_pdf_regular_character(byte) {
                self.output.push(byte);
            } else {
                write!(self.output, "#{byte:02X}")?;
            }
        }
        // A bare slash would absorb a number or keyword written after it.
        if name.is_empty() {
            self.output.push(b' ');
        }
        Ok(())
    }

    /// Writes a string between parentheses.
    ///
    /// Line endings are escaped because a reader turns each unescaped one into a line feed.
    pub(crate) fn write_literal_string(&mut self, bytes: &[u8]) {
        self.output.push(b'(');
        for &byte in bytes {
            match byte {
                b'\\' | b'(' | b')' => self.output.extend_from_slice(&[b'\\', byte]),
                b'\r' => self.output.extend_from_slice(b"\\r"),
                b'\n' => self.output.extend_from_slice(b"\\n"),
                _ => self.output.push(byte),
            }
        }
        self.output.push(b')');
    }

    /// Writes a string as hexadecimal digits between angle brackets.
    fn write_hexadecimal_string(&mut self, bytes: &[u8]) -> WriteResult<()> {
        self.output.push(b'<');
        self.write_hexadecimal_data(bytes)
    }

    /// Writes `bytes` as hexadecimal digits, through the `>` that ends them.
    fn write_hexadecimal_data(&mut self, bytes: &[u8]) -> WriteResult<()> {
        for byte in bytes {
            write!(self.output, "{byte:02X}")?;
        }
        self.output.push(b'>');
        Ok(())
    }

    /// Writes an inline image, from `BI` through `EI`. `data` is what remains to be encoded
    /// with `ASCIIHexDecode`, the first filter that `dictionary` names.
    ///
    /// Hexadecimal digits cannot be mistaken for the `EI` that ends the image.
    pub(crate) fn write_inline_image(
        &mut self,
        dictionary: &Dictionary,
        data: &[u8],
    ) -> WriteResult<()> {
        self.write_token(format_args!("BI"))?;
        self.write_entries(dictionary.iter())?;
        self.write_token(format_args!("ID"))?;
        self.end_line();
        self.write_hexadecimal_data(data)?;
        self.end_line();
        self.write_token(format_args!("EI"))
    }

    /// Writes a stream.
    ///
    /// A stream read from a file may hold decoded data while its dictionary still names
    /// the filters that were removed. When `filters_applied` is set, `/Filter` and
    /// `/DecodeParms` must be dropped, and `/Length` always follows the data written.
    fn write_stream(&mut self, stream: &StreamObject) -> WriteResult<()> {
        let length = ObjectVariant::Integer(i64::try_from(stream.raw_data().len())?);
        let entries = stream
            .dictionary
            .iter()
            .filter(|(key, _)| match *key {
                b"Length" => false,
                b"Filter" | b"DecodeParms" => !stream.filters_applied(),
                _ => true,
            })
            .chain([(b"Length".as_slice(), &length)]);
        self.output.extend_from_slice(b"<<");
        self.write_entries(entries)?;
        self.output.extend_from_slice(b">>\nstream\n");
        self.output.extend_from_slice(stream.raw_data());
        self.output.extend_from_slice(b"\nendstream");
        Ok(())
    }
}
