//! Writing XFDF.

use crate::{
    error::{FormDataError, FormDataResult},
    field_name_tree::NamedNode,
    form_data::FormData,
    xml_text::XmlText,
};

/// What is before the fields.
const START: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
    <xfdf xmlns=\"http://ns.adobe.com/xfdf/\" xml:space=\"preserve\">\n<fields>\n";
/// What is after the fields.
const END: &str = "</fields>\n</xfdf>\n";

impl FormData {
    /// Writes the data as an XFDF file.
    ///
    /// # Errors
    /// Fails when a name has too many parts, or a name or value has a control character, which
    /// XML cannot represent.
    pub fn to_xfdf(&self) -> FormDataResult<String> {
        let root = NamedNode::root(self)?;
        let mut file = START.to_owned();
        for field in &root.kids {
            field.write_xfdf(&mut file)?;
        }
        file.push_str(END);
        Ok(file)
    }
}

impl NamedNode<'_> {
    /// Appends the element for the field or group to `file`.
    fn write_xfdf(&self, file: &mut String) -> FormDataResult<()> {
        let unrepresentable = || FormDataError::UnrepresentableText(self.name.to_owned());
        file.push_str("<field name=\"");
        XmlText(self.name)
            .encode(file)
            .ok_or_else(unrepresentable)?;
        file.push_str("\">");
        let texts = self.value.map(|value| value.texts());
        // An empty list is written as an empty text, since no value would leave a field as it is.
        let texts = texts.map(|texts| match texts {
            [] => vec![""],
            _ => texts.iter().map(String::as_str).collect(),
        });
        for text in texts.unwrap_or_default() {
            file.push_str("<value>");
            XmlText(text).encode(file).ok_or_else(unrepresentable)?;
            file.push_str("</value>");
        }
        for kid in &self.kids {
            kid.write_xfdf(file)?;
        }
        file.push_str("</field>\n");
        Ok(())
    }
}
