//! Dates.

use std::{fmt, ops::RangeInclusive, str::FromStr};

use pdf_object_reader::{
    FromPdfObject, ObjectAccess, ObjectContext, ObjectReadError, ReadResult,
    object_variant::ObjectVariant,
};
use pdf_object_writer::{ObjectStore, ObjectWriteResult, TextString, ToPdfObject};
use thiserror::Error;

use crate::decoded_text::DecodedText;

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

/// The form PDF dates have, such as `D:20260131093000+02'00'`.
impl ToPdfObject for PdfDate {
    fn to_pdf_object(&self, objects: &mut ObjectStore) -> ObjectWriteResult<ObjectVariant> {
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
        let date = format!(
            "D:{year:04}{month:02}{day:02}{hour:02}{minute:02}{second:02}{sign}{:02}'{:02}'",
            offset / 60,
            offset % 60,
        );
        TextString(&date).to_pdf_object(objects)
    }
}

/// Reads a PDF date. Parts left out at its end have their lowest value, and a date without an
/// offset is taken to be in UTC.
impl FromPdfObject for PdfDate {
    fn from_pdf_object(context: ObjectContext<'_, impl ObjectAccess + ?Sized>) -> ReadResult<Self> {
        let DecodedText(text) = context.decode()?;
        let text = text.trim();
        let parts = DateParts {
            rest: text.strip_prefix("D:").unwrap_or(text),
        };
        parts.date().map_err(|source| ObjectReadError::Decode {
            target: "date",
            source: Box::new(source),
        })
    }
}

/// A text is not a PDF date.
#[derive(Debug, Error)]
#[error("not a PDF date")]
struct InvalidDate;

/// The parts of a date that are still to be parsed.
struct DateParts<'a> {
    /// The text after the parsed parts.
    rest: &'a str,
}

impl DateParts<'_> {
    /// The date that all of the parts make up.
    fn date(mut self) -> Result<PdfDate, InvalidDate> {
        let date = PdfDate {
            year: self.number(4, 0..=9999)?.ok_or(InvalidDate)?,
            month: self.number(2, 1..=12)?.unwrap_or(1),
            day: self.number(2, 1..=31)?.unwrap_or(1),
            hour: self.number(2, 0..=23)?.unwrap_or(0),
            minute: self.number(2, 0..=59)?.unwrap_or(0),
            second: self.number(2, 0..=59)?.unwrap_or(0),
            utc_offset_minutes: self.utc_offset()?,
        };
        if !self.rest.is_empty() {
            return Err(InvalidDate);
        }
        Ok(date)
    }

    /// Takes a number of `digits` digits within `range`; `None` when no digit follows.
    fn number<T: FromStr + PartialOrd>(
        &mut self,
        digits: usize,
        range: RangeInclusive<T>,
    ) -> Result<Option<T>, InvalidDate> {
        if !self.rest.starts_with(|next: char| next.is_ascii_digit()) {
            return Ok(None);
        }
        let (number, rest) = self.rest.split_at_checked(digits).ok_or(InvalidDate)?;
        let number = number.parse().map_err(|_| InvalidDate)?;
        if !range.contains(&number) {
            return Err(InvalidDate);
        }
        self.rest = rest;
        Ok(Some(number))
    }

    /// Takes the offset from UTC in minutes, with or without apostrophes.
    fn utc_offset(&mut self) -> Result<i16, InvalidDate> {
        let mut characters = self.rest.chars();
        let direction: i16 = match characters.next() {
            None => return Ok(0),
            Some('+') => 1,
            Some('-') => -1,
            // Some producers write zeros after it.
            Some('Z') => 0,
            Some(_) => return Err(InvalidDate),
        };
        self.rest = characters.as_str();
        let hours: i16 = self.number(2, 0..=23)?.unwrap_or(0);
        self.skip_apostrophe();
        let minutes = self.number(2, 0..=59)?.unwrap_or(0);
        self.skip_apostrophe();
        let offset = hours.saturating_mul(60).saturating_add(minutes);
        Ok(offset.saturating_mul(direction))
    }

    /// Takes an apostrophe, if one follows.
    fn skip_apostrophe(&mut self) {
        self.rest = self.rest.strip_prefix('\'').unwrap_or(self.rest);
    }
}
