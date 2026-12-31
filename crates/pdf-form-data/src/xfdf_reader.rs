//! Reading XFDF.

use crate::{
    data_collector::{DataCollector, MAX_NAME_PARTS},
    error::{FormDataError, FormDataResult},
    form_data::{FormData, FormDataValue},
    xml_reader::{XmlEvent, XmlReader},
};

/// A field or group whose element has not ended yet.
struct OpenField {
    /// Its full name.
    name: String,
    /// Its values so far.
    values: Vec<String>,
}

impl OpenField {
    /// The value; `None` when the element had none.
    fn value(mut self) -> Option<FormDataValue> {
        match self.values.len() {
            0 => None,
            1 => self.values.pop().map(FormDataValue::Text),
            _ => Some(FormDataValue::List(self.values)),
        }
    }
}

/// Reads the elements of an XFDF file.
struct XfdfReader<'a> {
    /// The file.
    xml: XmlReader<'a>,
    /// The fields and groups that have not ended yet.
    open: Vec<OpenField>,
    /// The fields that have.
    collector: DataCollector,
}

impl FormData {
    /// Reads an XFDF file in UTF-8. Fields without a value are left out. Formatted text is
    /// passed over, since fields with it have it without its format as well.
    ///
    /// # Errors
    /// Fails when the file is damaged, declares a document type or exceeds the limits.
    pub fn from_xfdf(file: &[u8]) -> FormDataResult<Self> {
        let mut reader = XfdfReader {
            xml: XmlReader::new(file)?,
            open: Vec::new(),
            collector: DataCollector::default(),
        };
        reader.read_root()?;
        Ok(reader.collector.data)
    }
}

impl XfdfReader<'_> {
    /// Reads the outermost element.
    fn read_root(&mut self) -> FormDataResult<()> {
        let Some(XmlEvent::Start { name: "xfdf", .. }) = self.xml.next()? else {
            return Err(FormDataError::UnknownFormat);
        };
        while let Some(event) = self.xml.next()? {
            match event {
                XmlEvent::Start { name: "fields", .. } => self.read_fields()?,
                XmlEvent::Start { .. } => self.skip()?,
                XmlEvent::End | XmlEvent::Text(_) => {}
            }
        }
        Ok(())
    }

    /// Reads the fields up to the end of the element with all of them.
    fn read_fields(&mut self) -> FormDataResult<()> {
        while let Some(event) = self.xml.next()? {
            match event {
                XmlEvent::Start {
                    name: "field",
                    attributes,
                } => {
                    if self.open.len() >= MAX_NAME_PARTS {
                        return Err(FormDataError::TooLarge);
                    }
                    let name = attributes.value("name")?.unwrap_or_default();
                    let group = self.open.last().map_or("", |group| group.name.as_str());
                    self.open.push(OpenField {
                        name: self.collector.enter(group, &name)?,
                        values: Vec::new(),
                    });
                }
                XmlEvent::Start { name: "value", .. } => {
                    let value = self.read_value()?;
                    if let Some(field) = self.open.last_mut() {
                        field.values.push(value);
                    }
                }
                XmlEvent::Start { .. } => self.skip()?,
                XmlEvent::Text(_) => {}
                XmlEvent::End => {
                    let Some(field) = self.open.pop() else {
                        return Ok(());
                    };
                    let name = field.name.clone();
                    if let Some(value) = field.value() {
                        self.collector.add(name, value)?;
                    }
                }
            }
        }
        Ok(())
    }

    /// Reads the text up to the end of the element that was started last.
    fn read_value(&mut self) -> FormDataResult<String> {
        let mut value = String::new();
        while let Some(event) = self.xml.next()? {
            match event {
                XmlEvent::Text(text) => value.push_str(&text),
                XmlEvent::Start { .. } => self.skip()?,
                XmlEvent::End => break,
            }
        }
        Ok(value)
    }

    /// Passes over the element that was started last.
    fn skip(&mut self) -> FormDataResult<()> {
        let depth = self.xml.depth();
        while self.xml.depth() >= depth {
            if self.xml.next()?.is_none() {
                break;
            }
        }
        Ok(())
    }
}
