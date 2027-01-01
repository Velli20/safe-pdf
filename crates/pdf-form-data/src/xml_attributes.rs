//! The attributes of XML elements.

use crate::{
    error::{FormDataError, FormDataResult},
    xml_text::XmlText,
};

/// The attributes in a tag, as they are in the file.
#[derive(Clone, Copy)]
pub(crate) struct XmlAttributes<'a>(pub(crate) &'a str);

/// An attribute.
struct XmlAttribute<'a> {
    /// Its name.
    name: &'a str,
    /// Its value, with references.
    value: XmlText<'a>,
}

impl<'a> XmlAttributes<'a> {
    /// The value of the attribute `name`, if there is one.
    ///
    /// # Errors
    /// Fails when the attributes are not well-formed.
    pub(crate) fn value(mut self, name: &str) -> FormDataResult<Option<String>> {
        let mut value = None;
        while let Some(attribute) = self.next()? {
            if attribute.name == name && value.is_none() {
                value = Some(attribute.value.decode()?.into_owned());
            }
        }
        Ok(value)
    }

    /// Takes the next attribute.
    fn next(&mut self) -> FormDataResult<Option<XmlAttribute<'a>>> {
        let rest = self.0.trim_start();
        if rest.is_empty() {
            return Ok(None);
        }
        let damaged = || FormDataError::Xml("an attribute without a value");
        let (name, rest) = rest.split_once('=').ok_or_else(damaged)?;
        let rest = rest.trim_start();
        let quote = rest
            .chars()
            .next()
            .filter(|quote| matches!(quote, '"' | '\''))
            .ok_or_else(damaged)?;
        let rest = rest.strip_prefix(quote).ok_or_else(damaged)?;
        let (value, rest) = rest.split_once(quote).ok_or_else(damaged)?;
        self.0 = rest;
        Ok(Some(XmlAttribute {
            name: name.trim_end(),
            value: XmlText(value),
        }))
    }
}
