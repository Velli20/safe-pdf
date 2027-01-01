//! The parts of Word files that are not the text.

use std::fmt::Write;

use num_traits::ToPrimitive;

use crate::{
    document_block::{DocumentBlocks, DocumentProperties, Heading},
    exported_image::ExportedImage,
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
/// The font size of text when the document does not tell, in points.
const TEXT_SIZE: f32 = 11.0;

/// The types of all parts.
pub(crate) const CONTENT_TYPES: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
<Default Extension="xml" ContentType="application/xml"/>
<Default Extension="jpg" ContentType="image/jpeg"/>
<Default Extension="png" ContentType="image/png"/>
<Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/>
<Override PartName="/word/styles.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.styles+xml"/>
<Override PartName="/word/numbering.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.numbering+xml"/>
<Override PartName="/docProps/core.xml" ContentType="application/vnd.openxmlformats-package.core-properties+xml"/>
</Types>"#;

/// The parts that the file starts with.
pub(crate) const PACKAGE_RELATIONSHIPS: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/>
<Relationship Id="rId2" Type="http://schemas.openxmlformats.org/package/2006/relationships/metadata/core-properties" Target="docProps/core.xml"/>
</Relationships>"#;

/// The start of the relationships of the text, with those that all files have.
const DOCUMENT_RELATIONSHIPS: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Id="styles" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles" Target="styles.xml"/>
<Relationship Id="numbering" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/numbering" Target="numbering.xml"/>
"#;

/// The styles of list items and tables, which end the part with the styles.
const LAST_STYLES: &str = r#"<w:style w:type="paragraph" w:styleId="ListParagraph">
<w:name w:val="List Paragraph"/><w:basedOn w:val="Normal"/><w:qFormat/>
<w:pPr><w:spacing w:after="60"/></w:pPr></w:style>
<w:style w:type="table" w:default="1" w:styleId="TableNormal"><w:name w:val="Normal Table"/>
<w:tblPr><w:tblCellMar><w:left w:w="108" w:type="dxa"/><w:right w:w="108" w:type="dxa"/>
</w:tblCellMar></w:tblPr></w:style></w:styles>"#;

/// The parts that the text refers to, among them `images`.
pub(crate) fn document_relationships(images: &[ExportedImage]) -> String {
    let mut xml = DOCUMENT_RELATIONSHIPS.to_owned();
    for (index, image) in images.iter().enumerate() {
        let _ = write!(
            xml,
            "<Relationship Id=\"image{index}\" Target=\"media/{}\" \
             Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/image\"/>",
            image.file_name(index)
        );
    }
    xml.push_str("</Relationships>");
    xml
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
}

impl DocumentBlocks {
    /// The part with the styles of text, headings, list items and tables.
    pub(crate) fn to_styles_xml(&self) -> String {
        let text = self.text_size.unwrap_or(TEXT_SIZE);
        let size = half_points(text);
        let language = self.properties.language.as_ref();
        let language = language.map_or_else(String::new, |language| {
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
        xml.push_str(LAST_STYLES);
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
