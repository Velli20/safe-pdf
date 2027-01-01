//! A reader of the XML that form data needs.
//!
//! It has no document types, and with them no entities of a file's own and nothing external.

use std::borrow::Cow;

use crate::{
    error::{FormDataError, FormDataResult},
    xml_attributes::XmlAttributes,
    xml_text::XmlText,
};

/// A part of an XML file.
pub(crate) enum XmlEvent<'a> {
    /// The start of an element.
    Start {
        /// Its name without a namespace prefix.
        name: &'a str,
        /// Its attributes.
        attributes: XmlAttributes<'a>,
    },
    /// The end of the element that was started last and has not ended yet.
    End,
    /// Text.
    Text(Cow<'a, str>),
}

/// Reads an XML file from start to end.
pub(crate) struct XmlReader<'a> {
    /// What was not read yet.
    rest: &'a str,
    /// The names of the elements that have not ended yet, with their prefixes.
    open: Vec<&'a str>,
    /// Whether the last tag was that of an element without content, whose end comes next.
    is_empty_element: bool,
    /// Whether there was an element.
    has_root: bool,
}

impl<'a> XmlReader<'a> {
    /// Reads `file`.
    ///
    /// # Errors
    /// Fails when it is not in UTF-8.
    pub(crate) fn new(file: &'a [u8]) -> FormDataResult<Self> {
        let text = std::str::from_utf8(file).map_err(|_| FormDataError::Encoding)?;
        Ok(Self {
            rest: text.strip_prefix('\u{FEFF}').unwrap_or(text),
            open: Vec::new(),
            is_empty_element: false,
            has_root: false,
        })
    }

    /// The number of elements that have not ended yet.
    pub(crate) fn depth(&self) -> usize {
        self.open.len()
    }

    /// Reads on to the next event; `None` at the end of the file.
    ///
    /// # Errors
    /// Fails when the file is not well-formed or declares a document type.
    pub(crate) fn next(&mut self) -> FormDataResult<Option<XmlEvent<'a>>> {
        if self.is_empty_element {
            self.is_empty_element = false;
            self.open.pop();
            return Ok(Some(XmlEvent::End));
        }
        loop {
            if self.rest.is_empty() {
                if self.open.is_empty() && self.has_root {
                    return Ok(None);
                }
                return Err(FormDataError::Xml("an element without an end"));
            }
            let Some(tag) = self.rest.strip_prefix('<') else {
                if let Some(text) = self.text()? {
                    return Ok(Some(XmlEvent::Text(text)));
                }
                continue;
            };
            if let Some(instruction) = tag.strip_prefix('?') {
                self.instruction(instruction)?;
            } else if let Some(comment) = tag.strip_prefix("!--") {
                self.take(comment, "-->")?;
            } else if let Some(data) = tag.strip_prefix("![CDATA[") {
                let data = self.take(data, "]]>")?;
                if self.open.is_empty() {
                    return Err(FormDataError::Xml("text outside of the elements"));
                }
                return Ok(Some(XmlEvent::Text(Cow::Borrowed(data))));
            } else if tag.starts_with('!') {
                return Err(FormDataError::DocumentType);
            } else if let Some(end) = tag.strip_prefix('/') {
                let name = self.take(end, ">")?.trim_end();
                if self.open.pop() != Some(name) {
                    return Err(FormDataError::Xml("an end without a start"));
                }
                return Ok(Some(XmlEvent::End));
            } else {
                return self.start(tag).map(Some);
            }
        }
    }

    /// Reads on to `end` in `rest`, which is left after what was read so far, and returns what
    /// is before it.
    fn take(&mut self, rest: &'a str, end: &str) -> FormDataResult<&'a str> {
        let (taken, rest) = rest
            .split_once(end)
            .ok_or(FormDataError::Xml("a tag without an end"))?;
        self.rest = rest;
        Ok(taken)
    }

    /// Reads the text up to the next tag. `None` when it is space outside of the elements.
    fn text(&mut self) -> FormDataResult<Option<Cow<'a, str>>> {
        let end = self.rest.find('<').unwrap_or(self.rest.len());
        let (text, rest) = self.rest.split_at(end);
        self.rest = rest;
        if !self.open.is_empty() {
            return XmlText(text).decode().map(Some);
        }
        if text.trim().is_empty() {
            return Ok(None);
        }
        Err(FormDataError::Xml("text outside of the elements"))
    }

    /// Reads the processing instruction or XML declaration `instruction`.
    fn instruction(&mut self, instruction: &'a str) -> FormDataResult<()> {
        let instruction = self.take(instruction, "?>")?;
        let Some(declaration) = instruction.strip_prefix("xml ") else {
            return Ok(());
        };
        match XmlAttributes(declaration).value("encoding")? {
            Some(encoding)
                if !encoding.eq_ignore_ascii_case("UTF-8")
                    && !encoding.eq_ignore_ascii_case("US-ASCII") =>
            {
                Err(FormDataError::Encoding)
            }
            _ => Ok(()),
        }
    }

    /// Reads the start of an element, whose name is at the start of `tag`.
    fn start(&mut self, tag: &'a str) -> FormDataResult<XmlEvent<'a>> {
        if self.open.is_empty() && self.has_root {
            return Err(FormDataError::Xml("several outermost elements"));
        }
        // Attribute values can contain the character that ends tags.
        let mut quote = None;
        let end = tag.bytes().position(|byte| {
            match quote {
                Some(open) if open == byte => quote = None,
                Some(_) => {}
                None if matches!(byte, b'"' | b'\'') => quote = Some(byte),
                None => return byte == b'>',
            }
            false
        });
        let (content, rest) = end
            .and_then(|end| tag.split_at_checked(end))
            .ok_or(FormDataError::Xml("a tag without an end"))?;
        self.rest = rest.strip_prefix('>').unwrap_or(rest);
        let element = content.strip_suffix('/');
        self.is_empty_element = element.is_some();
        let element = element.unwrap_or(content);
        let name_end = element
            .find(|character: char| character.is_ascii_whitespace())
            .unwrap_or(element.len());
        let (qualified, attributes) = element.split_at(name_end);
        if qualified.is_empty() || qualified.contains(['<', '&', '"', '\'', '=']) {
            return Err(FormDataError::Xml("an element without a name"));
        }
        self.has_root = true;
        self.open.push(qualified);
        let name = qualified.rsplit_once(':').map(|(_, name)| name);
        Ok(XmlEvent::Start {
            name: name.unwrap_or(qualified),
            attributes: XmlAttributes(attributes),
        })
    }
}
