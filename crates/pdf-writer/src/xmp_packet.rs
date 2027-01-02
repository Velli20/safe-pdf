//! Metadata streams.

use pdf_object_reader::object_variant::ObjectVariant;
use pdf_object_writer::{DictionaryEncoder, ObjectStore, ObjectWriteResult, ToPdfObject};
use pdf_standards::Conformance;

use crate::{metadata::DocumentMetadata, text_list::TextList};

/// The metadata stream of a document.
#[derive(Debug, Clone)]
pub(crate) struct XmpPacket {
    /// The XML packet.
    xml: Vec<u8>,
}

impl XmpPacket {
    /// Writes `metadata`, declaring the standards the document meets.
    #[must_use]
    pub(crate) fn new(metadata: &DocumentMetadata, conformance: &[Conformance]) -> Self {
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
        if let Some(keywords) = TextList::joining(&metadata.keywords) {
            writer.property("pdf:Keywords", keywords.as_str());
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
        // Later parts of PDF/A no longer ask for it.
        if conformance.iter().any(|standard| standard.is_pdf_a2())
            && conformance.iter().any(|standard| standard.is_accessible())
        {
            writer.xml.push_str(ACCESSIBILITY_SCHEMA);
        }
        writer.xml.push_str(PACKET_END);
        Self::from_xml(writer.xml)
    }

    /// A stream with the whole packet `xml`.
    pub(crate) fn from_xml(xml: String) -> Self {
        Self {
            xml: xml.into_bytes(),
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

/// The description of the properties that declare PDF/UA, which PDF/A-2 asks for because it does
/// not know them.
const ACCESSIBILITY_SCHEMA: &str = concat!(
    "<pdfaExtension:schemas",
    " xmlns:pdfaExtension=\"http://www.aiim.org/pdfa/ns/extension/\"",
    " xmlns:pdfaSchema=\"http://www.aiim.org/pdfa/ns/schema#\"",
    " xmlns:pdfaProperty=\"http://www.aiim.org/pdfa/ns/property#\">\n",
    "<rdf:Bag><rdf:li rdf:parseType=\"Resource\">\n",
    "<pdfaSchema:schema>PDF/UA identification schema</pdfaSchema:schema>\n",
    "<pdfaSchema:namespaceURI>http://www.aiim.org/pdfua/ns/id/</pdfaSchema:namespaceURI>\n",
    "<pdfaSchema:prefix>pdfuaid</pdfaSchema:prefix>\n",
    "<pdfaSchema:property><rdf:Seq><rdf:li rdf:parseType=\"Resource\">\n",
    "<pdfaProperty:name>part</pdfaProperty:name>\n",
    "<pdfaProperty:valueType>Integer</pdfaProperty:valueType>\n",
    "<pdfaProperty:category>internal</pdfaProperty:category>\n",
    "<pdfaProperty:description>Part of PDF/UA the document conforms to",
    "</pdfaProperty:description>\n",
    "</rdf:li></rdf:Seq></pdfaSchema:property>\n",
    "</rdf:li></rdf:Bag></pdfaExtension:schemas>\n",
);

/// Writes XMP properties.
#[derive(Default)]
pub(crate) struct XmpWriter {
    /// The packet so far.
    xml: String,
}

impl XmpWriter {
    /// Begins properties of the document called `about`, which are in `namespace` with `prefix`.
    pub(crate) fn start_description(&mut self, about: &str, prefix: &str, namespace: &str) {
        self.xml.push_str("<rdf:Description rdf:about=\"");
        self.text(&about.replace('"', ""));
        self.xml
            .push_str(&format!("\" xmlns:{prefix}=\"{namespace}\">\n"));
    }

    /// Ends the properties of a document.
    pub(crate) fn end_description(&mut self) {
        self.xml.push_str("</rdf:Description>\n");
    }

    /// What was written.
    pub(crate) fn into_xml(self) -> String {
        self.xml
    }

    /// Writes a property with one value.
    fn property(&mut self, name: &str, value: &str) {
        self.xml.push_str(&format!("<{name}>"));
        self.text(value);
        self.xml.push_str(&format!("</{name}>\n"));
    }

    /// Writes a property that may have a value per language, with only the default one.
    pub(crate) fn localized(&mut self, name: &str, value: &str) {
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
    pub(crate) fn standard(&mut self, standard: Conformance) {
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
    fn to_pdf_object(&self, objects: &mut ObjectStore) -> ObjectWriteResult<ObjectVariant> {
        let mut dictionary = DictionaryEncoder::new(objects);
        dictionary.name(b"Type", b"Metadata");
        dictionary.name(b"Subtype", b"XML");
        Ok(dictionary.finish_stream(self.xml.clone()))
    }
}
