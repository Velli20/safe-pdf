//! Embedded program selection and format handling, separate from font metadata.

use pdf_object_reader::pdf_name::PdfName;
use pdf_object_reader::{FromPdfObject, ObjectAccess, ObjectContext, ReadResult};

use crate::{
    error::FontError,
    font::{FontProgramFormat, FontSource},
    pdf::PdfFontDescriptor,
};

/// A font's `/FontDescriptor`, resolved once and decoded both for its metrics and for the
/// embedded program `P` its font kind reads.
pub(crate) struct FontDescriptorEntry<P> {
    /// Metrics and flags the descriptor declares.
    pub(crate) descriptor: PdfFontDescriptor,
    /// The embedded program, or `None` when it is absent or malformed.
    pub(crate) program: Option<P>,
}

impl<P: FromPdfObject> FromPdfObject for FontDescriptorEntry<P> {
    fn from_pdf_object(
        mut context: ObjectContext<'_, impl ObjectAccess + ?Sized>,
    ) -> ReadResult<Self> {
        // A bad program must not discard the descriptor's metrics and flags.
        let program = context.reborrow().decode::<P>().ok();
        Ok(Self {
            descriptor: context.decode()?,
            program,
        })
    }
}

impl<P: Into<FontSource>> FontDescriptorEntry<P> {
    /// Erases the program kind so the arms of a font-kind match share one type.
    pub(crate) fn into_source(self) -> FontDescriptorEntry<FontSource> {
        FontDescriptorEntry {
            descriptor: self.descriptor,
            program: self.program.map(Into::into),
        }
    }
}

impl Default for FontDescriptorEntry<FontSource> {
    fn default() -> Self {
        Self {
            descriptor: PdfFontDescriptor::default(),
            program: None,
        }
    }
}

/// Type 1 program read from a FontDescriptor, with FontFile3 taking precedence over FontFile.
pub(crate) struct Type1Program(FontSource);
/// TrueType program read from a FontDescriptor's FontFile2, which may instead hold an
/// OpenType container with CFF outlines.
pub(crate) struct TrueTypeProgram(FontSource);
/// CIDFontType0 program read from a FontDescriptor: CFF from FontFile3, or otherwise a classic
/// Type 1 program from FontFile, whose glyph indices CIDs address directly.
pub(crate) struct CidType0Program(FontSource);
/// Simple-font CFF stream, either bare CFF or an OpenType container. Data carrying the `OTTO`
/// signature is an OpenType container whatever its `/Subtype` declares.
struct SimpleCffProgram(FontSource);
/// CID-keyed CFF stream, either bare CFF or an OpenType container. Data carrying the `OTTO`
/// signature is an OpenType container whatever its `/Subtype` declares.
struct CidCffProgram(FontSource);
/// Raw Type 1 stream.
struct RawType1Program(FontSource);
/// Raw FontFile2 stream, labelled OpenType/CFF when its data carries the `OTTO` signature.
struct RawTrueTypeProgram(FontSource);

impl FromPdfObject for Type1Program {
    fn from_pdf_object(context: ObjectContext<'_, impl ObjectAccess + ?Sized>) -> ReadResult<Self> {
        let mut context = context.dictionary()?;
        // Presence, including an invalid value, deliberately prevents FontFile fallback.
        if context.contains(b"FontFile3") {
            context
                .required::<SimpleCffProgram>(b"FontFile3")
                .map(|program| Self(program.0))
        } else {
            context
                .required::<RawType1Program>(b"FontFile")
                .map(|program| Self(program.0))
        }
    }
}

impl FromPdfObject for TrueTypeProgram {
    fn from_pdf_object(context: ObjectContext<'_, impl ObjectAccess + ?Sized>) -> ReadResult<Self> {
        context
            .dictionary()?
            .required::<RawTrueTypeProgram>(b"FontFile2")
            .map(|program| Self(program.0))
    }
}

impl FromPdfObject for CidType0Program {
    fn from_pdf_object(context: ObjectContext<'_, impl ObjectAccess + ?Sized>) -> ReadResult<Self> {
        let mut context = context.dictionary()?;
        // Presence, including an invalid value, deliberately prevents FontFile fallback.
        if context.contains(b"FontFile3") {
            context
                .required::<CidCffProgram>(b"FontFile3")
                .map(|program| Self(program.0))
        } else {
            context
                .required::<RawType1Program>(b"FontFile")
                .map(|program| Self(program.0))
        }
    }
}

impl From<Type1Program> for FontSource {
    fn from(program: Type1Program) -> Self {
        program.0
    }
}

impl From<TrueTypeProgram> for FontSource {
    fn from(program: TrueTypeProgram) -> Self {
        program.0
    }
}

impl From<CidType0Program> for FontSource {
    fn from(program: CidType0Program) -> Self {
        program.0
    }
}

impl FromPdfObject for RawType1Program {
    fn from_pdf_object(context: ObjectContext<'_, impl ObjectAccess + ?Sized>) -> ReadResult<Self> {
        let context = context.stream()?;
        Ok(Self(FontSource::Memory {
            data: context.stream().shared_data(),
            format: FontProgramFormat::Type1,
            face_index: 0,
        }))
    }
}

impl FromPdfObject for RawTrueTypeProgram {
    fn from_pdf_object(context: ObjectContext<'_, impl ObjectAccess + ?Sized>) -> ReadResult<Self> {
        let data = context.stream()?.stream().shared_data();
        let format = if data.starts_with(b"OTTO") {
            FontProgramFormat::GlyphIndexedOpenTypeCff
        } else {
            FontProgramFormat::TrueType
        };
        Ok(Self(FontSource::Memory {
            data,
            format,
            face_index: 0,
        }))
    }
}

impl FromPdfObject for SimpleCffProgram {
    fn from_pdf_object(context: ObjectContext<'_, impl ObjectAccess + ?Sized>) -> ReadResult<Self> {
        let mut context = context.stream()?;
        let data = context.stream().shared_data();
        let subtype = context.dictionary().optional::<PdfName>(b"Subtype")?;
        let format = if data.starts_with(b"OTTO") {
            FontProgramFormat::OpenTypeCff
        } else {
            match subtype.as_deref().unwrap_or(b"OpenType") {
                b"Type1C" | b"CIDFontType0C" => FontProgramFormat::Cff,
                b"OpenType" => FontProgramFormat::OpenTypeCff,
                other => {
                    return Err(FontError::UnsupportedFontSubtype {
                        subtype: String::from_utf8_lossy(other).into_owned(),
                    }
                    .into());
                }
            }
        };
        Ok(Self(FontSource::Memory {
            data,
            format,
            face_index: 0,
        }))
    }
}

impl FromPdfObject for CidCffProgram {
    /// Keeps standalone CID CFF raw for the Type 0 driver, which validates its structure.
    /// Type1C is accepted for producers that use that label for CID-keyed data.
    fn from_pdf_object(context: ObjectContext<'_, impl ObjectAccess + ?Sized>) -> ReadResult<Self> {
        let mut context = context.stream()?;
        let data = context.stream().shared_data();
        let subtype = context.dictionary().optional::<PdfName>(b"Subtype")?;
        let format = if data.starts_with(b"OTTO") {
            FontProgramFormat::OpenTypeCff
        } else {
            match subtype.as_deref().unwrap_or(b"OpenType") {
                b"Type1C" | b"CIDFontType0C" => FontProgramFormat::CidCff,
                b"OpenType" => FontProgramFormat::OpenTypeCff,
                other => {
                    return Err(FontError::UnsupportedFontSubtype {
                        subtype: String::from_utf8_lossy(other).into_owned(),
                    }
                    .into());
                }
            }
        };
        Ok(Self(FontSource::Memory {
            data,
            format,
            face_index: 0,
        }))
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::panic, clippy::expect_used)]
mod tests {
    use super::*;
    use pdf_object_reader::{
        EmptySource, ObjectReader, dictionary::Dictionary, object_variant::ObjectVariant,
        stream::StreamObject,
    };

    fn descriptor_with_cff(subtype: &[u8], data: &'static [u8]) -> Dictionary {
        let stream_dictionary = Dictionary::from_entries([(
            b"Subtype".as_slice(),
            pdf_object_reader::pdf_string::PdfString::from(
                subtype,
                pdf_object_reader::string_kind::StringKind::Name,
            ),
        )]);
        let stream = StreamObject::new(1, 0, stream_dictionary, data);
        Dictionary::from_entries([(b"FontFile3".as_slice(), ObjectVariant::Stream(stream))])
    }

    fn memory_source(source: FontSource) -> (bytes::Bytes, FontProgramFormat) {
        let FontSource::Memory { data, format, .. } = source else {
            panic!("an embedded CFF program should be an in-memory source");
        };
        (data, format)
    }

    #[test]
    fn cid_font_type0c_remains_raw_cff() {
        let descriptor = descriptor_with_cff(b"CIDFontType0C", b"raw-cff");
        let source = ObjectReader::new(EmptySource)
            .read::<CidType0Program>(&ObjectVariant::Dictionary(descriptor))
            .expect("the raw CID-CFF source should parse");
        let (data, format) = memory_source(FontSource::from(source));

        assert_eq!(format, FontProgramFormat::CidCff);
        assert_eq!(data.as_ref(), b"raw-cff");
    }

    #[test]
    fn cid_open_type_remains_open_type() {
        let descriptor = descriptor_with_cff(b"OpenType", b"open-type");
        let source = ObjectReader::new(EmptySource)
            .read::<CidType0Program>(&ObjectVariant::Dictionary(descriptor))
            .expect("the OpenType source should parse");
        let (data, format) = memory_source(FontSource::from(source));

        assert_eq!(format, FontProgramFormat::OpenTypeCff);
        assert_eq!(data.as_ref(), b"open-type");
    }

    #[test]
    fn simple_type1c_remains_raw_cff() {
        let descriptor = descriptor_with_cff(b"Type1C", b"raw-cff");
        let source = ObjectReader::new(EmptySource)
            .read::<Type1Program>(&ObjectVariant::Dictionary(descriptor))
            .expect("the raw simple CFF source should parse");
        let (data, format) = memory_source(FontSource::from(source));

        assert_eq!(format, FontProgramFormat::Cff);
        assert_eq!(data.as_ref(), b"raw-cff");
    }

    #[test]
    fn type1c_with_open_type_signature_is_open_type_cff() {
        let descriptor = descriptor_with_cff(b"Type1C", b"OTTO-cff");
        let source = ObjectReader::new(EmptySource)
            .read::<Type1Program>(&ObjectVariant::Dictionary(descriptor))
            .expect("the OpenType source labelled Type1C should parse");
        let (data, format) = memory_source(FontSource::from(source));

        assert_eq!(format, FontProgramFormat::OpenTypeCff);
        assert_eq!(data.as_ref(), b"OTTO-cff");
    }

    #[test]
    fn cid_type0_reads_type1_font_file() {
        let stream = StreamObject::new(1, 0, Dictionary::default(), b"%!PS-AdobeFont".as_slice());
        let descriptor =
            Dictionary::from_entries([(b"FontFile".as_slice(), ObjectVariant::Stream(stream))]);
        let source = ObjectReader::new(EmptySource)
            .read::<CidType0Program>(&ObjectVariant::Dictionary(descriptor))
            .expect("a FontFile program should back a CIDFontType0 descendant");
        let (data, format) = memory_source(FontSource::from(source));

        assert_eq!(format, FontProgramFormat::Type1);
        assert_eq!(data.as_ref(), b"%!PS-AdobeFont");
    }

    #[test]
    fn font_file2_with_open_type_signature_is_glyph_indexed_open_type_cff() {
        let stream = StreamObject::new(1, 0, Dictionary::default(), b"OTTO-cff".as_slice());
        let descriptor =
            Dictionary::from_entries([(b"FontFile2".as_slice(), ObjectVariant::Stream(stream))]);
        let source = ObjectReader::new(EmptySource)
            .read::<TrueTypeProgram>(&ObjectVariant::Dictionary(descriptor))
            .expect("the FontFile2 source should parse");
        let (data, format) = memory_source(FontSource::from(source));

        assert_eq!(format, FontProgramFormat::GlyphIndexedOpenTypeCff);
        assert_eq!(data.as_ref(), b"OTTO-cff");
    }
}
