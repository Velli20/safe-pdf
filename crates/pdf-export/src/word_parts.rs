//! The parts of Word files that are not the text.

use std::fmt::Write;

use num_traits::ToPrimitive;

use crate::{
    document_block::{DocumentProperties, Heading},
    exported_image::{ExportedImage, ImageFormat},
    xml_text::XmlText,
};

/// The start of each part.
pub(crate) const XML_DECLARATION: &str =
    "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n";
/// The namespaces of parts with text.
pub(crate) const NAMESPACES: &str = "xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\" \
     xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\" \
     xmlns:wp=\"http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing\" \
     xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\" \
     xmlns:pic=\"http://schemas.openxmlformats.org/drawingml/2006/picture\"";
/// The start of the type of relationships between parts.
const RELATIONSHIP: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
/// The start of the type of parts.
const WORD_TYPE: &str = "application/vnd.openxmlformats-officedocument.wordprocessingml";
/// The namespace of lists of relationships.
const RELATIONSHIPS: &str = "http://schemas.openxmlformats.org/package/2006/relationships";
/// The type of the core properties.
const CORE_PROPERTIES: &str =
    "http://schemas.openxmlformats.org/package/2006/relationships/metadata/core-properties";
/// The font size of text when the document does not tell, in points.
const TEXT_SIZE: f32 = 11.0;

/// The types of all parts.
pub(crate) fn content_types() -> String {
    let mut xml = format!(
        "{XML_DECLARATION}<Types \
         xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\">\
         <Default Extension=\"rels\" \
         ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/>\
         <Default Extension=\"xml\" ContentType=\"application/xml\"/>"
    );
    for format in [ImageFormat::Jpeg, ImageFormat::Png] {
        let _ = write!(
            xml,
            "<Default Extension=\"{}\" ContentType=\"{}\"/>",
            format.extension(),
            format.content_type()
        );
    }
    let parts = [
        ("document", "document.main"),
        ("styles", "styles"),
        ("numbering", "numbering"),
    ];
    for (name, kind) in parts {
        let _ = write!(
            xml,
            "<Override PartName=\"/word/{name}.xml\" ContentType=\"{WORD_TYPE}.{kind}+xml\"/>"
        );
    }
    xml.push_str(
        "<Override PartName=\"/docProps/core.xml\" \
         ContentType=\"application/vnd.openxmlformats-package.core-properties+xml\"/></Types>",
    );
    xml
}

/// The parts that the file starts with.
pub(crate) fn package_relationships() -> String {
    format!(
        "{XML_DECLARATION}<Relationships xmlns=\"{RELATIONSHIPS}\">\
         <Relationship Id=\"rId1\" Type=\"{RELATIONSHIP}/officeDocument\" \
         Target=\"word/document.xml\"/>\
         <Relationship Id=\"rId2\" Type=\"{CORE_PROPERTIES}\" Target=\"docProps/core.xml\"/>\
         </Relationships>"
    )
}

/// The parts that the text refers to, among them `images`.
pub(crate) fn document_relationships(images: &[ExportedImage]) -> String {
    let mut xml = format!(
        "{XML_DECLARATION}<Relationships xmlns=\"{RELATIONSHIPS}\">\
         <Relationship Id=\"styles\" Type=\"{RELATIONSHIP}/styles\" Target=\"styles.xml\"/>\
         <Relationship Id=\"numbering\" Type=\"{RELATIONSHIP}/numbering\" \
         Target=\"numbering.xml\"/>"
    );
    for (index, image) in images.iter().enumerate() {
        let _ = write!(
            xml,
            "<Relationship Id=\"image{index}\" Type=\"{RELATIONSHIP}/image\" Target=\"media/{}\"/>",
            image.file_name(index)
        );
    }
    xml.push_str("</Relationships>");
    xml
}

impl ImageFormat {
    /// The media type.
    fn content_type(self) -> &'static str {
        match self {
            Self::Jpeg => "image/jpeg",
            Self::Png => "image/png",
        }
    }
}

impl DocumentProperties {
    /// The part with the title and authors.
    pub(crate) fn to_core_xml(&self) -> String {
        let mut xml = format!(
            "{XML_DECLARATION}<cp:coreProperties \
             xmlns:cp=\"http://schemas.openxmlformats.org/package/2006/metadata/core-properties\" \
             xmlns:dc=\"http://purl.org/dc/elements/1.1/\">"
        );
        if let Some(title) = &self.title {
            let _ = write!(xml, "<dc:title>{}</dc:title>", XmlText(title));
        }
        if !self.authors.is_empty() {
            let authors = self.authors.join("; ");
            let _ = write!(xml, "<dc:creator>{}</dc:creator>", XmlText(&authors));
        }
        if let Some(language) = &self.language {
            let _ = write!(xml, "<dc:language>{}</dc:language>", XmlText(language));
        }
        xml.push_str("</cp:coreProperties>");
        xml
    }

    /// The part with the styles of text, headings, list items and tables.
    pub(crate) fn to_styles_xml(&self) -> String {
        let text = self.text_size.unwrap_or(TEXT_SIZE);
        let size = half_points(text);
        let language = self.language.as_ref().map_or_else(String::new, |language| {
            format!("<w:lang w:val=\"{}\"/>", XmlText(language))
        });
        let mut xml = format!(
            "{XML_DECLARATION}<w:styles {NAMESPACES}><w:docDefaults><w:rPrDefault><w:rPr>\
             <w:sz w:val=\"{size}\"/><w:szCs w:val=\"{size}\"/>{language}</w:rPr></w:rPrDefault>\
             <w:pPrDefault><w:pPr><w:spacing w:after=\"120\"/></w:pPr></w:pPrDefault>\
             </w:docDefaults><w:style w:type=\"paragraph\" w:default=\"1\" w:styleId=\"Normal\">\
             <w:name w:val=\"Normal\"/><w:qFormat/></w:style>"
        );
        for level in 1..=Heading::DEEPEST_LEVEL {
            let index = usize::from(level.saturating_sub(1));
            let size = self.heading_sizes.get(index).copied().unwrap_or(text);
            let size = half_points(size);
            let outline = level.saturating_sub(1);
            let _ = write!(
                xml,
                "<w:style w:type=\"paragraph\" w:styleId=\"Heading{level}\">\
                 <w:name w:val=\"heading {level}\"/><w:basedOn w:val=\"Normal\"/>\
                 <w:next w:val=\"Normal\"/><w:qFormat/><w:pPr><w:keepNext/>\
                 <w:spacing w:before=\"240\" w:after=\"120\"/><w:outlineLvl w:val=\"{outline}\"/>\
                 </w:pPr><w:rPr><w:b/><w:bCs/><w:sz w:val=\"{size}\"/><w:szCs w:val=\"{size}\"/>\
                 </w:rPr></w:style>"
            );
        }
        xml.push_str(
            "<w:style w:type=\"paragraph\" w:styleId=\"ListParagraph\">\
             <w:name w:val=\"List Paragraph\"/><w:basedOn w:val=\"Normal\"/><w:qFormat/><w:pPr>\
             <w:spacing w:after=\"60\"/></w:pPr></w:style>\
             <w:style w:type=\"table\" w:default=\"1\" w:styleId=\"TableNormal\">\
             <w:name w:val=\"Normal Table\"/><w:tblPr><w:tblCellMar>\
             <w:left w:w=\"108\" w:type=\"dxa\"/><w:right w:w=\"108\" w:type=\"dxa\"/>\
             </w:tblCellMar></w:tblPr></w:style></w:styles>",
        );
        xml
    }
}

/// A font size in half points, within what Word allows.
fn half_points(size: f32) -> u32 {
    (size * 2.0)
        .round()
        .to_u32()
        .map_or(22, |size| size.clamp(2, 3276))
}
