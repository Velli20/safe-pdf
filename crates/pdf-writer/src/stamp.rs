//! Marks on content that is added to pages apart from what they are about.

use pdf_content_stream_operators::{
    marked_content_operators::{BeginMarkedContentWithProps, MarkedContentProperties},
    variants::PdfOperatorVariant,
};
use pdf_object_reader::{
    FromPdfObject, ObjectAccess, ObjectContext, ObjectReadError, ReadResult,
    dictionary::Dictionary, object_variant::ObjectVariant, pdf_name::PdfName,
};
use pdf_object_writer::{ObjectStore, ObjectWriteResult, TextString, ToPdfObject};

/// The tag of content that is not part of what the document says.
pub(crate) const ARTIFACT: &[u8] = b"Artifact";
/// The entry with the name of a stamp, which PDF does not define.
const NAME: &[u8] = b"SafePDF_Name";

/// What a stamp is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum StampKind {
    /// A page header.
    Header,
    /// A page footer.
    Footer,
    /// A watermark over or behind the page.
    Watermark,
}

/// A page header, footer or watermark that is marked as one, so that it can be found and removed.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Stamp {
    /// What it is.
    pub kind: StampKind,
    /// The name it was added with. Those added by other software have none.
    pub name: Option<String>,
}

impl StampKind {
    /// The name PDF gives the kind of artifact.
    fn pdf_name(self) -> &'static [u8] {
        match self {
            Self::Header => b"Header",
            Self::Footer => b"Footer",
            Self::Watermark => b"Watermark",
        }
    }
}

/// Reads the `/Subtype` of an artifact.
impl FromPdfObject for StampKind {
    fn from_pdf_object(context: ObjectContext<'_, impl ObjectAccess + ?Sized>) -> ReadResult<Self> {
        let name: PdfName = context.decode()?;
        [Self::Header, Self::Footer, Self::Watermark]
            .into_iter()
            .find(|kind| kind.pdf_name() == name.as_bytes())
            .ok_or_else(|| ObjectReadError::Decode {
                target: "stamp",
                source: "another kind of artifact".into(),
            })
    }
}

/// Reads the properties of an artifact.
impl FromPdfObject for Stamp {
    fn from_pdf_object(context: ObjectContext<'_, impl ObjectAccess + ?Sized>) -> ReadResult<Self> {
        let mut properties = context.dictionary()?;
        Ok(Self {
            kind: properties.required(b"Subtype")?,
            name: properties.lenient(NAME),
        })
    }
}

impl Stamp {
    /// The operator that begins the content of the stamp.
    ///
    /// # Errors
    /// Fails when the name cannot be written.
    pub(crate) fn begin(&self) -> ObjectWriteResult<PdfOperatorVariant> {
        let mut properties = Dictionary::from_entries([
            (
                b"Type".as_slice(),
                ObjectVariant::name_from_bytes(b"Pagination"),
            ),
            (
                b"Subtype",
                ObjectVariant::name_from_bytes(self.kind.pdf_name()),
            ),
        ]);
        if let Some(name) = &self.name {
            let name = TextString(name).to_pdf_object(&mut ObjectStore::default())?;
            properties.insert(NAME, name);
        }
        Ok(PdfOperatorVariant::BeginMarkedContentWithProps(
            BeginMarkedContentWithProps::new(
                PdfName::from(ARTIFACT),
                Some(MarkedContentProperties::Inline(properties)),
            ),
        ))
    }
}
