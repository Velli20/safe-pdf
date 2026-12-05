//! Embedded program selection and format handling, separate from font metadata.

use bytes::Bytes;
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

/// The bytes of an embedded program stream, before any format is assigned.
struct ProgramStream(Bytes);

/// A FontFile3 stream, classified by its `/Subtype` and data. Data carrying the `OTTO`
/// signature is an OpenType container whatever its `/Subtype` declares.
enum CffStream {
    /// Bare CFF, labelled `/Type1C` or `/CIDFontType0C`. Producers use either label for either
    /// keying, so the font kind reading it decides the format.
    Bare(Bytes),
    /// An OpenType container with CFF outlines.
    OpenType(Bytes),
}

/// A Type 1-family program: FontFile3 when the descriptor has that key, otherwise FontFile.
enum PostScriptProgram {
    /// A FontFile3 program.
    Cff(CffStream),
    /// A classic Type 1 program from FontFile.
    Type1(Bytes),
}

impl PostScriptProgram {
    /// Builds the source, labelling bare CFF with the format its font kind loads it as.
    fn into_source(self, bare_cff: FontProgramFormat) -> FontSource {
        match self {
            Self::Cff(CffStream::Bare(data)) => FontSource::Memory {
                data,
                format: bare_cff,
                face_index: 0,
            },
            Self::Cff(CffStream::OpenType(data)) => FontSource::Memory {
                data,
                format: FontProgramFormat::OpenTypeCff,
                face_index: 0,
            },
            Self::Type1(data) => FontSource::Memory {
                data,
                format: FontProgramFormat::Type1,
                face_index: 0,
            },
        }
    }
}

impl FromPdfObject for Type1Program {
    fn from_pdf_object(context: ObjectContext<'_, impl ObjectAccess + ?Sized>) -> ReadResult<Self> {
        let program: PostScriptProgram = context.decode()?;
        Ok(Self(program.into_source(FontProgramFormat::Cff)))
    }
}

impl FromPdfObject for CidType0Program {
    /// Labels bare CFF as CID-keyed for the Type 0 driver, which validates its structure.
    fn from_pdf_object(context: ObjectContext<'_, impl ObjectAccess + ?Sized>) -> ReadResult<Self> {
        let program: PostScriptProgram = context.decode()?;
        Ok(Self(program.into_source(FontProgramFormat::CidCff)))
    }
}

impl FromPdfObject for TrueTypeProgram {
    /// Labels FontFile2 data carrying the `OTTO` signature as glyph-indexed OpenType/CFF.
    fn from_pdf_object(context: ObjectContext<'_, impl ObjectAccess + ?Sized>) -> ReadResult<Self> {
        let ProgramStream(data) = context.dictionary()?.required(b"FontFile2")?;
        let format = if data.starts_with(OPEN_TYPE_CFF_SIGNATURE) {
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

impl FromPdfObject for PostScriptProgram {
    fn from_pdf_object(context: ObjectContext<'_, impl ObjectAccess + ?Sized>) -> ReadResult<Self> {
        let mut context = context.dictionary()?;
        // Presence, including an invalid value, deliberately prevents FontFile fallback.
        match context.present(b"FontFile3") {
            Some(cff) => cff.map(Self::Cff),
            None => {
                let ProgramStream(data) = context.required(b"FontFile")?;
                Ok(Self::Type1(data))
            }
        }
    }
}

impl FromPdfObject for CffStream {
    fn from_pdf_object(context: ObjectContext<'_, impl ObjectAccess + ?Sized>) -> ReadResult<Self> {
        let mut context = context.stream()?;
        let data = context.stream().shared_data();
        // The data decides before the label does: producers often embed a whole OpenType
        // container under `/Type1C` or `/CIDFontType0C`, and reading it as bare CFF would fail
        // on the `sfnt` header. When the signature is present, `/Subtype` is never read, so a
        // missing, unknown or malformed label does not reject a usable program.
        if data.starts_with(OPEN_TYPE_CFF_SIGNATURE) {
            return Ok(Self::OpenType(data));
        }
        let subtype = context.dictionary().optional::<PdfName>(b"Subtype")?;
        match subtype.as_deref().unwrap_or(b"OpenType") {
            b"Type1C" | b"CIDFontType0C" => Ok(Self::Bare(data)),
            b"OpenType" => Ok(Self::OpenType(data)),
            other => Err(FontError::UnsupportedFontSubtype {
                subtype: String::from_utf8_lossy(other).into_owned(),
            }
            .into()),
        }
    }
}

impl FromPdfObject for ProgramStream {
    fn from_pdf_object(context: ObjectContext<'_, impl ObjectAccess + ?Sized>) -> ReadResult<Self> {
        Ok(Self(context.stream()?.stream().shared_data()))
    }
}

/// The `sfnt` version tag of an OpenType container with CFF outlines.
const OPEN_TYPE_CFF_SIGNATURE: &[u8] = b"OTTO";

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
