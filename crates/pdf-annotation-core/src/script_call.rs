//! Reading and writing of scripts that are a single call with literal arguments.
//!
//! Nothing is run. A script that is anything else than such a call is not understood.

use std::fmt::{self, Write};

/// The longest script that is looked at. Calls with literal arguments are far shorter.
const MAX_SCRIPT_LENGTH: usize = 1 << 16;

/// A literal argument of a call.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum ScriptValue {
    /// A number.
    Number(f64),
    /// A string.
    Text(String),
    /// A truth value.
    Boolean(bool),
    /// A list of strings.
    List(Vec<String>),
}

impl ScriptValue {
    /// The whole number from 0 to 255 that this is.
    pub(crate) fn as_small_number(&self) -> Option<u8> {
        let Self::Number(number) = self else {
            return None;
        };
        num_traits::cast::ToPrimitive::to_u8(number).filter(|small| f64::from(*small) == *number)
    }

    /// The truth value that this is or, as in older scripts, the number stands for.
    pub(crate) fn as_flag(&self) -> Option<bool> {
        match self {
            Self::Boolean(value) => Some(*value),
            Self::Number(number) => Some(*number != 0.0),
            Self::Text(_) | Self::List(_) => None,
        }
    }

    /// The string that this is.
    pub(crate) fn as_text(&self) -> Option<&str> {
        match self {
            Self::Text(text) => Some(text),
            _ => None,
        }
    }
}

impl fmt::Display for ScriptValue {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Number(number) => write!(formatter, "{number}"),
            Self::Text(text) => QuotedText(text).fmt(formatter),
            Self::Boolean(value) => write!(formatter, "{value}"),
            Self::List(values) => {
                formatter.write_str("new Array(")?;
                for (index, value) in values.iter().enumerate() {
                    if index > 0 {
                        formatter.write_str(", ")?;
                    }
                    QuotedText(value).fmt(formatter)?;
                }
                formatter.write_char(')')
            }
        }
    }
}

/// A string as a script states it, in ASCII.
struct QuotedText<'a>(&'a str);

impl fmt::Display for QuotedText<'_> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_char('"')?;
        let mut units = [0_u16; 2];
        for character in self.0.chars() {
            match character {
                '"' | '\\' => write!(formatter, "\\{character}")?,
                ' '..='~' => formatter.write_char(character)?,
                _ => {
                    for unit in character.encode_utf16(&mut units) {
                        write!(formatter, "\\u{unit:04x}")?;
                    }
                }
            }
        }
        formatter.write_char('"')
    }
}

/// A script that calls one function.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ScriptCall {
    /// The name of the function.
    pub(crate) function: String,
    /// The arguments.
    pub(crate) arguments: Vec<ScriptValue>,
}

impl ScriptCall {
    /// A call of `function`.
    pub(crate) fn new<const N: usize>(function: &str, arguments: [ScriptValue; N]) -> Self {
        Self {
            function: function.to_owned(),
            arguments: arguments.into(),
        }
    }

    /// Reads `script`; `None` when it is anything but one call with literal arguments.
    pub(crate) fn parse(script: &str) -> Option<Self> {
        if script.len() > MAX_SCRIPT_LENGTH {
            return None;
        }
        let mut reader = ScriptReader { rest: script };
        let function = reader.word()?.to_owned();
        let arguments = reader.arguments(ScriptReader::value)?;
        while reader.accept(';') {}
        reader.rest.is_empty().then_some(Self {
            function,
            arguments,
        })
    }
}

impl fmt::Display for ScriptCall {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}(", self.function)?;
        for (index, argument) in self.arguments.iter().enumerate() {
            if index > 0 {
                formatter.write_str(", ")?;
            }
            argument.fmt(formatter)?;
        }
        formatter.write_str(");")
    }
}

/// Reads the parts of a call.
struct ScriptReader<'a> {
    /// What has not been read yet.
    rest: &'a str,
}

impl<'a> ScriptReader<'a> {
    /// Skips spaces and line breaks.
    fn skip_space(&mut self) {
        self.rest = self.rest.trim_start();
    }

    /// Takes `expected` with the space around it, if it is next.
    fn accept(&mut self, expected: char) -> bool {
        self.skip_space();
        let Some(rest) = self.rest.strip_prefix(expected) else {
            return false;
        };
        self.rest = rest;
        self.skip_space();
        true
    }

    /// Takes the characters up to the first that `is_part` does not accept.
    fn take_while(&mut self, is_part: impl Fn(char) -> bool) -> Option<&'a str> {
        self.skip_space();
        let end = self.rest.find(|character| !is_part(character));
        let (taken, rest) = self.rest.split_at(end.unwrap_or(self.rest.len()));
        self.rest = rest;
        (!taken.is_empty()).then_some(taken)
    }

    /// Takes a name.
    fn word(&mut self) -> Option<&'a str> {
        self.take_while(|character| character.is_ascii_alphanumeric() || character == '_')
    }

    /// Takes a list in parentheses, whose elements `element` reads.
    fn arguments<T>(&mut self, element: impl Fn(&mut Self) -> Option<T>) -> Option<Vec<T>> {
        if !self.accept('(') {
            return None;
        }
        self.elements(')', element)
    }

    /// Takes the elements of a list up to `end`.
    fn elements<T>(
        &mut self,
        end: char,
        element: impl Fn(&mut Self) -> Option<T>,
    ) -> Option<Vec<T>> {
        let mut elements = Vec::new();
        if self.accept(end) {
            return Some(elements);
        }
        loop {
            elements.push(element(self)?);
            if self.accept(end) {
                return Some(elements);
            }
            if !self.accept(',') {
                return None;
            }
        }
    }

    /// Takes a literal.
    fn value(&mut self) -> Option<ScriptValue> {
        self.skip_space();
        let first = self.rest.chars().next()?;
        if matches!(first, '"' | '\'') {
            return self.text().map(ScriptValue::Text);
        }
        if self.accept('[') {
            return self.elements(']', Self::text).map(ScriptValue::List);
        }
        if matches!(first, '-' | '.') || first.is_ascii_digit() {
            let number = self.take_while(|character| {
                character.is_ascii_digit() || matches!(character, '-' | '.')
            })?;
            return number.parse().ok().map(ScriptValue::Number);
        }
        match self.word()? {
            "true" => Some(ScriptValue::Boolean(true)),
            "false" => Some(ScriptValue::Boolean(false)),
            "new" if self.word()? == "Array" => self.arguments(Self::text).map(ScriptValue::List),
            "Array" => self.arguments(Self::text).map(ScriptValue::List),
            _ => None,
        }
    }

    /// Takes a string in either kind of quotes.
    fn text(&mut self) -> Option<String> {
        self.skip_space();
        let mut characters = self.rest.chars();
        let quote = characters
            .next()
            .filter(|first| matches!(first, '"' | '\''))?;
        let mut units = Vec::new();
        let mut buffer = [0_u16; 2];
        loop {
            let character = match characters.next()? {
                end if end == quote => break,
                '\n' | '\r' => return None,
                '\\' => match characters.next()? {
                    'u' => {
                        let digits: String = characters.by_ref().take(4).collect();
                        units.push(Self::code_unit(&digits, 4)?);
                        continue;
                    }
                    'x' => {
                        let digits: String = characters.by_ref().take(2).collect();
                        units.push(Self::code_unit(&digits, 2)?);
                        continue;
                    }
                    'n' => '\n',
                    'r' => '\r',
                    't' => '\t',
                    escaped if escaped.is_ascii_alphanumeric() => return None,
                    escaped => escaped,
                },
                character => character,
            };
            units.extend_from_slice(character.encode_utf16(&mut buffer));
        }
        self.rest = characters.as_str();
        String::from_utf16(&units).ok()
    }

    /// The code unit that `length` hexadecimal digits stand for.
    fn code_unit(digits: &str, length: usize) -> Option<u16> {
        let is_complete =
            digits.len() == length && digits.bytes().all(|digit| digit.is_ascii_hexdigit());
        is_complete.then(|| u16::from_str_radix(digits, 16).ok())?
    }
}
