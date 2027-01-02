//! Changes to the metadata stream that a document has.

use std::ops::Range;

use crate::xmp_packet::{XmpPacket, XmpWriter};

/// What ends the list of descriptions.
const DESCRIPTIONS_END: &str = "</rdf:RDF>";

/// The XML of a metadata stream. Properties are found by their usual prefixes, without reading the
/// XML as a whole.
pub(crate) struct XmpDocument {
    /// The XML.
    xml: String,
}

/// A namespace of metadata properties.
#[derive(Clone, Copy)]
pub(crate) struct XmpNamespace {
    /// The usual prefix.
    pub(crate) prefix: &'static str,
    /// The name.
    pub(crate) name: &'static str,
}

/// The namespace of titles.
pub(crate) const DUBLIN_CORE: XmpNamespace = XmpNamespace {
    prefix: "dc",
    name: "http://purl.org/dc/elements/1.1/",
};

/// The namespace of the properties that declare PDF/UA.
pub(crate) const PDF_UA: XmpNamespace = XmpNamespace {
    prefix: "pdfuaid",
    name: "http://www.aiim.org/pdfua/ns/id/",
};

impl XmpDocument {
    /// Reads `data`; `None` when it is not text in UTF-8.
    pub(crate) fn read(data: &[u8]) -> Option<Self> {
        let xml = str::from_utf8(data).ok()?.to_owned();
        Some(Self { xml })
    }

    /// The value of the property `name`, which has its prefix. Of several, such as those for other
    /// languages, this is the first.
    pub(crate) fn value(&self, name: &str) -> Option<String> {
        if let Some(element) = self.element(name) {
            let mut rest = self.xml.get(element)?;
            // The text between tags is the first that is not blank.
            while let Some((_, after)) = rest.split_once('>') {
                let (text, _) = after.split_once('<')?;
                if !text.trim().is_empty() {
                    return Some(Self::unescaped(text.trim()));
                }
                rest = after;
            }
            return None;
        }
        let (_, after) = self.xml.split_once(&format!("{name}="))?;
        let quote = after.chars().next()?;
        let value = after.get(quote.len_utf8()..)?.split(quote).next()?;
        Some(Self::unescaped(value))
    }

    /// Replaces the properties `names`, all in `namespace`, by those that `write` adds. `None` when
    /// there is no place for them.
    pub(crate) fn with_properties(
        mut self,
        namespace: XmpNamespace,
        names: &[&str],
        write: impl FnOnce(&mut XmpWriter),
    ) -> Option<XmpPacket> {
        for name in names {
            while let Some(element) = self.element(name) {
                self.xml.replace_range(element, "");
            }
            while let Some(attribute) = self.attribute(name) {
                self.xml.replace_range(attribute, "");
            }
        }
        let end = self.xml.rfind(DESCRIPTIONS_END)?;
        // All descriptions are about the same document.
        let about = self.value("rdf:about").unwrap_or_default();
        let mut writer = XmpWriter::default();
        let XmpNamespace { prefix, name } = namespace;
        writer.start_description(&about, prefix, name);
        write(&mut writer);
        writer.end_description();
        self.xml.insert_str(end, &writer.into_xml());
        Some(XmpPacket::from_xml(self.xml))
    }

    /// Where the element `name` is, with its tags.
    fn element(&self, name: &str) -> Option<Range<usize>> {
        let opening = format!("<{name}");
        let start = self.xml.match_indices(&opening).find_map(|(start, _)| {
            let next = self.xml.get(start.checked_add(opening.len())?..)?;
            let ends_name = next.starts_with(|one: char| one.is_whitespace() || one == '>');
            ends_name.then_some(start)
        })?;
        let closing = format!("</{name}>");
        let length = self.xml.get(start..)?.find(&closing)?;
        let end = start.checked_add(length)?.checked_add(closing.len())?;
        Some(start..end)
    }

    /// Where the attribute `name` with its value is.
    fn attribute(&self, name: &str) -> Option<Range<usize>> {
        let opening = format!("{name}=");
        let start = self.xml.find(&opening)?;
        let value = start.checked_add(opening.len())?;
        let rest = self.xml.get(value..)?;
        let quote = rest
            .chars()
            .next()
            .filter(|one| matches!(one, '"' | '\''))?;
        let length = rest.get(1..)?.find(quote)?;
        Some(start..value.checked_add(length)?.checked_add(2)?)
    }

    /// `text` with the characters that XML escapes.
    fn unescaped(text: &str) -> String {
        let text = text.replace("&lt;", "<").replace("&gt;", ">");
        let text = text.replace("&quot;", "\"").replace("&apos;", "'");
        text.replace("&amp;", "&")
    }
}
