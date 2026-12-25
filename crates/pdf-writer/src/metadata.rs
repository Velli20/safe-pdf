//! Descriptive metadata.

use std::fmt;

use pdf_object_reader::object_variant::ObjectVariant;

use crate::{
    conformance::Conformance, dictionary_encoder::DictionaryEncoder, encode::ToPdfObject,
    error::WriteResult, object_store::ObjectStore,
};

/// A date and time with its offset from UTC.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PdfDate {
    /// The year.
    pub year: u16,
    /// The month, from 1.
    pub month: u8,
    /// The day of the month, from 1.
    pub day: u8,
    /// The hour, from 0 to 23.
    pub hour: u8,
    /// The minute.
    pub minute: u8,
    /// The second.
    pub second: u8,
    /// Minutes ahead of UTC.
    pub utc_offset_minutes: i16,
}

/// The form XMP uses, such as `2026-01-31T09:30:00+02:00`.
impl fmt::Display for PdfDate {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Self {
            year,
            month,
            day,
            hour,
            minute,
            second,
            utc_offset_minutes,
        } = *self;
        let sign = if utc_offset_minutes < 0 { '-' } else { '+' };
        let offset = utc_offset_minutes.unsigned_abs();
        write!(
            formatter,
            "{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}{sign}{:02}:{:02}",
            offset / 60,
            offset % 60,
        )
    }
}

impl PdfDate {
    /// The form PDF dates have, such as `D:20260131093000+02'00'`.
    pub(crate) fn to_pdf_date(self) -> String {
        let Self {
            year,
            month,
            day,
            hour,
            minute,
            second,
            utc_offset_minutes,
        } = self;
        let sign = if utc_offset_minutes < 0 { '-' } else { '+' };
        let offset = utc_offset_minutes.unsigned_abs();
        format!(
            "D:{year:04}{month:02}{day:02}{hour:02}{minute:02}{second:02}{sign}{:02}'{:02}'",
            offset / 60,
            offset % 60,
        )
    }
}

/// What a document says about itself.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DocumentMetadata {
    /// The title. PDF/UA requires one.
    pub title: Option<String>,
    /// The authors.
    pub authors: Vec<String>,
    /// The subject.
    pub subject: Option<String>,
    /// The keywords.
    pub keywords: Vec<String>,
    /// The application the content was made with.
    pub creator: Option<String>,
    /// The natural language, such as `en-US`. PDF/UA requires one.
    pub language: Option<String>,
    /// When the document was created.
    pub created: Option<PdfDate>,
    /// When the document was last changed.
    pub modified: Option<PdfDate>,
}

/// The metadata stream of a document.
#[derive(Debug, Clone)]
pub struct XmpPacket {
    /// The XML packet.
    xml: Vec<u8>,
}

impl XmpPacket {
    /// Writes `metadata`, declaring the standards the document meets.
    #[must_use]
    pub fn new(metadata: &DocumentMetadata, conformance: &[Conformance]) -> Self {
        let mut writer = XmpWriter {
            xml: PACKET_START.to_owned(),
        };
        if let Some(title) = &metadata.title {
            writer.localized("dc:title", title);
        }
        writer.list("dc:creator", "rdf:Seq", &metadata.authors);
        if let Some(subject) = &metadata.subject {
            writer.localized("dc:description", subject);
        }
        writer.list("dc:subject", "rdf:Bag", &metadata.keywords);
        writer.list("dc:language", "rdf:Bag", metadata.language.as_slice());
        if !metadata.keywords.is_empty() {
            writer.property("pdf:Keywords", &metadata.keywords.join(", "));
        }
        if let Some(creator) = &metadata.creator {
            writer.property("xmp:CreatorTool", creator);
        }
        if let Some(created) = &metadata.created {
            writer.property("xmp:CreateDate", &created.to_string());
        }
        if let Some(modified) = &metadata.modified {
            writer.property("xmp:ModifyDate", &modified.to_string());
        }
        for standard in conformance {
            writer.standard(*standard);
        }
        writer.xml.push_str(PACKET_END);
        Self {
            xml: writer.xml.into_bytes(),
        }
    }
}

/// Everything before the properties. The byte-order mark lets tools that scan for the packet
/// recognize its encoding.
const PACKET_START: &str = concat!(
    "<?xpacket begin=\"\u{FEFF}\" id=\"W5M0MpCehiHzreSzNTczkc9d\"?>\n",
    "<x:xmpmeta xmlns:x=\"adobe:ns:meta/\">\n",
    "<rdf:RDF xmlns:rdf=\"http://www.w3.org/1999/02/22-rdf-syntax-ns#\">\n",
    "<rdf:Description rdf:about=\"\"",
    " xmlns:dc=\"http://purl.org/dc/elements/1.1/\"",
    " xmlns:xmp=\"http://ns.adobe.com/xap/1.0/\"",
    " xmlns:pdf=\"http://ns.adobe.com/pdf/1.3/\"",
    " xmlns:pdfaid=\"http://www.aiim.org/pdfa/ns/id/\"",
    " xmlns:pdfuaid=\"http://www.aiim.org/pdfua/ns/id/\">\n",
);

/// Everything after the properties.
const PACKET_END: &str = "</rdf:Description>\n</rdf:RDF>\n</x:xmpmeta>\n<?xpacket end=\"w\"?>";

/// Writes XMP properties.
struct XmpWriter {
    /// The packet so far.
    xml: String,
}

impl XmpWriter {
    /// Writes a property with one value.
    fn property(&mut self, name: &str, value: &str) {
        self.xml.push_str(&format!("<{name}>"));
        self.text(value);
        self.xml.push_str(&format!("</{name}>\n"));
    }

    /// Writes a property that may have a value per language, with only the default one.
    fn localized(&mut self, name: &str, value: &str) {
        self.xml
            .push_str(&format!("<{name}><rdf:Alt><rdf:li xml:lang=\"x-default\">"));
        self.text(value);
        self.xml
            .push_str(&format!("</rdf:li></rdf:Alt></{name}>\n"));
    }

    /// Writes a property with any number of values in a `container`; nothing without values.
    fn list(&mut self, name: &str, container: &str, values: &[String]) {
        if values.is_empty() {
            return;
        }
        self.xml.push_str(&format!("<{name}><{container}>"));
        for value in values {
            self.xml.push_str("<rdf:li>");
            self.text(value);
            self.xml.push_str("</rdf:li>");
        }
        self.xml.push_str(&format!("</{container}></{name}>\n"));
    }

    /// Declares that the document meets `standard`.
    fn standard(&mut self, standard: Conformance) {
        match standard {
            Conformance::PdfA2b => {
                self.property("pdfaid:part", "2");
                self.property("pdfaid:conformance", "B");
            }
            Conformance::PdfA2u => {
                self.property("pdfaid:part", "2");
                self.property("pdfaid:conformance", "U");
            }
            Conformance::PdfA4 => {
                self.property("pdfaid:part", "4");
                self.property("pdfaid:rev", "2020");
            }
            Conformance::PdfUa1 => self.property("pdfuaid:part", "1"),
            Conformance::PdfUa2 => {
                self.property("pdfuaid:part", "2");
                self.property("pdfuaid:rev", "2024");
            }
        }
    }

    /// Writes character data, leaving out the characters XML does not allow.
    fn text(&mut self, text: &str) {
        for character in text.chars() {
            match character {
                '&' => self.xml.push_str("&amp;"),
                '<' => self.xml.push_str("&lt;"),
                '>' => self.xml.push_str("&gt;"),
                '\t' | '\n' => self.xml.push(character),
                '\r' => self.xml.push_str("&#13;"),
                '\0'..='\u{1F}' | '\u{FFFE}' | '\u{FFFF}' => {}
                _ => self.xml.push(character),
            }
        }
    }
}

impl ToPdfObject for XmpPacket {
    fn to_pdf_object(&self, objects: &mut ObjectStore) -> WriteResult<ObjectVariant> {
        let mut dictionary = DictionaryEncoder::new(objects);
        dictionary.name(b"Type", b"Metadata");
        dictionary.name(b"Subtype", b"XML");
        Ok(dictionary.finish_stream(self.xml.clone()))
    }
}
