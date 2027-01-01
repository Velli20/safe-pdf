//! Dates and times as form fields show them.

use serde::{Deserialize, Serialize};

/// The names of the months in English, which the patterns of forms use everywhere.
const MONTHS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];

/// The names of the days of the week, from the one that days since a multiple of seven are.
const WEEKDAYS: [&str; 7] = [
    "Sunday",
    "Monday",
    "Tuesday",
    "Wednesday",
    "Thursday",
    "Friday",
    "Saturday",
];

/// The longest pattern.
const MAX_PATTERN_LENGTH: usize = 64;

/// The patterns that scripts call by a number.
const NUMBERED_PATTERNS: [&str; 14] = [
    "m/d",
    "m/d/yy",
    "mm/dd/yy",
    "mm/yy",
    "d-mmm",
    "d-mmm-yy",
    "dd-mmm-yy",
    "yy-mm-dd",
    "mmm-yy",
    "mmmm-yy",
    "mmm d, yyyy",
    "mmmm d, yyyy",
    "m/d/yy h:MM tt",
    "m/d/yy HH:MM",
];

/// How a field shows a date, as a pattern such as `yyyy-mm-dd`.
///
/// `d`, `dd`, `ddd` and `dddd` stand for the day of the month and its name, `m` to `mmmm` for the
/// month, `yy` and `yyyy` for the year, `H`, `HH`, `h` and `hh` for the hour of the day or half
/// day, `M` and `MM` for the minute, `s` and `ss` for the second, and `t` and `tt` for the half
/// of the day. A backslash makes the next character stand for itself, as do all others.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "typescript", ts(export_to = "annotation_contract.ts"))]
pub struct DateFormat {
    /// The pattern.
    pub pattern: String,
}

impl DateFormat {
    /// The format that scripts call `code`.
    pub(crate) fn from_code(code: u8) -> Option<Self> {
        let pattern = NUMBERED_PATTERNS.get(usize::from(code))?;
        Some(Self {
            pattern: (*pattern).to_owned(),
        })
    }

    /// Whether the pattern stands for a date.
    pub(crate) fn is_valid(&self) -> bool {
        self.pattern.len() <= MAX_PATTERN_LENGTH
            && !self.pattern.contains(char::is_control)
            && PatternPart::read(&self.pattern)
                .iter()
                .any(|part| matches!(part, PatternPart::Field { .. }))
    }

    /// How `value`, a date as someone enters it, is shown; `None` when it is not one.
    pub(crate) fn show(&self, value: &str) -> Option<String> {
        let parts = PatternPart::read(&self.pattern);
        Some(DateTime::parse(value, &parts)?.show(&parts))
    }
}

/// How a field shows a time.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "typescript", ts(export_to = "annotation_contract.ts"))]
#[serde(rename_all = "snake_case")]
pub enum TimeFormat {
    /// `14:30`
    #[default]
    HourMinute,
    /// `2:30 pm`
    HalfDayMinute,
    /// `14:30:15`
    HourSecond,
    /// `2:30:15 pm`
    HalfDaySecond,
}

impl TimeFormat {
    /// All of them, in the order in which scripts number them.
    const ALL: [Self; 4] = [
        Self::HourMinute,
        Self::HalfDayMinute,
        Self::HourSecond,
        Self::HalfDaySecond,
    ];

    /// The one that scripts call `code`.
    pub(crate) fn from_code(code: u8) -> Option<Self> {
        Self::ALL.get(usize::from(code)).copied()
    }

    /// The one with the pattern `pattern`.
    pub(crate) fn from_pattern(pattern: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|format| format.pattern() == pattern)
    }

    /// The number that scripts call this by.
    pub(crate) fn code(self) -> u8 {
        match self {
            Self::HourMinute => 0,
            Self::HalfDayMinute => 1,
            Self::HourSecond => 2,
            Self::HalfDaySecond => 3,
        }
    }

    /// The pattern, as [`DateFormat`] describes it.
    fn pattern(self) -> &'static str {
        match self {
            Self::HourMinute => "HH:MM",
            Self::HalfDayMinute => "h:MM tt",
            Self::HourSecond => "HH:MM:ss",
            Self::HalfDaySecond => "h:MM:ss tt",
        }
    }

    /// How `value`, a time as someone enters it, is shown; `None` when it is not one. The
    /// seconds and the half of the day can be left out.
    pub(crate) fn show(self, value: &str) -> Option<String> {
        let mut known = Self::ALL.into_iter().rev();
        let time = known
            .find_map(|format| DateTime::parse(value, &PatternPart::read(format.pattern())))?;
        Some(time.show(&PatternPart::read(self.pattern())))
    }
}

/// What a letter in a pattern stands for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum DateField {
    Day,
    Month,
    Year,
    Hour,
    HalfDayHour,
    Minute,
    Second,
    HalfDay,
}

impl DateField {
    /// What `letter` stands for, and up to how many of it are one field.
    fn of(letter: char) -> Option<Self> {
        Some(match letter {
            'd' => Self::Day,
            'm' => Self::Month,
            'y' => Self::Year,
            'H' => Self::Hour,
            'h' => Self::HalfDayHour,
            'M' => Self::Minute,
            's' => Self::Second,
            't' => Self::HalfDay,
            _ => return None,
        })
    }

    /// How many letters are at most one field.
    fn max_width(self) -> usize {
        match self {
            Self::Day | Self::Month | Self::Year => 4,
            _ => 2,
        }
    }
}

/// A part of a pattern.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PatternPart {
    /// Something of the date, in the form that the number of letters says.
    Field { field: DateField, width: usize },
    /// A character that stands for itself.
    Literal(char),
}

impl PatternPart {
    /// The parts of `pattern`.
    fn read(pattern: &str) -> Vec<Self> {
        let mut parts = Vec::new();
        let mut characters = pattern.chars().peekable();
        while let Some(character) = characters.next() {
            let Some(field) = DateField::of(character) else {
                let literal = match character {
                    '\\' => characters.next().unwrap_or(character),
                    _ => character,
                };
                parts.push(Self::Literal(literal));
                continue;
            };
            let mut width = 1_usize;
            while width < field.max_width() && characters.next_if_eq(&character).is_some() {
                width = width.saturating_add(1);
            }
            if field == DateField::Year && width == 3 {
                width = 4;
            }
            parts.push(Self::Field { field, width });
        }
        parts
    }
}

/// A date and time. What a pattern leaves out is as on the first of January 2000 at midnight,
/// a leap year.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct DateTime {
    year: u32,
    month: u32,
    day: u32,
    hour: u32,
    minute: u32,
    second: u32,
}

impl DateTime {
    /// Reads `value`, which has the fields of `parts` in their order. The marks between them can
    /// be others, and numbers can have fewer digits.
    fn parse(value: &str, parts: &[PatternPart]) -> Option<Self> {
        let mut date = Self {
            year: 2000,
            month: 1,
            day: 1,
            hour: 0,
            minute: 0,
            second: 0,
        };
        let mut is_afternoon = None;
        let mut reader = DateReader { rest: value };
        for part in parts {
            let PatternPart::Field { field, width } = *part else {
                continue;
            };
            reader.skip_marks();
            match (field, width) {
                (DateField::Day, 3..) => {
                    reader.name(&WEEKDAYS)?;
                }
                (DateField::Day, _) => date.day = reader.number(2)?,
                (DateField::Month, 3..) => date.month = reader.name(&MONTHS)?.checked_add(1)?,
                (DateField::Month, _) => date.month = reader.number(2)?,
                (DateField::Year, _) => date.year = reader.year()?,
                (DateField::Hour, _) => date.hour = reader.number(2)?,
                (DateField::HalfDayHour, _) => {
                    date.hour = reader.number(2).filter(|hour| (1..=12).contains(hour))?;
                }
                (DateField::Minute, _) => date.minute = reader.number(2)?,
                (DateField::Second, _) => date.second = reader.number(2)?,
                (DateField::HalfDay, _) => is_afternoon = Some(reader.half_day()?),
            }
        }
        reader.skip_marks();
        match is_afternoon {
            Some(true) if date.hour < 12 => date.hour = date.hour.checked_add(12)?,
            Some(false) if date.hour == 12 => date.hour = 0,
            _ => {}
        }
        (reader.rest.is_empty() && date.exists()).then_some(date)
    }

    /// Whether there is such a day and time.
    fn exists(&self) -> bool {
        let is_leap = self.year.is_multiple_of(4)
            && (!self.year.is_multiple_of(100) || self.year.is_multiple_of(400));
        let days = match self.month {
            4 | 6 | 9 | 11 => 30,
            2 if is_leap => 29,
            2 => 28,
            _ => 31,
        };
        (1..=12).contains(&self.month)
            && (1..=days).contains(&self.day)
            && self.hour < 24
            && self.minute < 60
            && self.second < 60
    }

    /// The name of the day of the week.
    fn weekday(&self) -> &'static str {
        // Counts years from March, so that leap days are at their end.
        let shift = u32::from(self.month < 3);
        let year = self.year.saturating_sub(shift);
        let month = self.month.saturating_add(shift.saturating_mul(12));
        let days = [
            year,
            year / 4,
            year / 400,
            month.saturating_add(1).saturating_mul(13) / 5,
            self.day,
            // Congruent to -1 modulo 7, so that the first is Sunday.
            6,
        ]
        .into_iter()
        .fold(0_u32, u32::saturating_add);
        // Subtracting the centuries is adding six of them.
        let days = days.saturating_add((year / 100).saturating_mul(6)) % 7;
        let name = usize::try_from(days).ok().and_then(|day| WEEKDAYS.get(day));
        name.copied().unwrap_or_default()
    }

    /// Writes the date with the parts `parts`.
    fn show(&self, parts: &[PatternPart]) -> String {
        let mut text = String::new();
        for part in parts {
            match *part {
                PatternPart::Literal(character) => text.push(character),
                PatternPart::Field { field, width } => text.push_str(&self.field(field, width)),
            }
        }
        text
    }

    /// The text of `field`, stated by `width` letters.
    fn field(&self, field: DateField, width: usize) -> String {
        let shortened = |name: &str| match width {
            3 => name.chars().take(3).collect(),
            _ => name.to_owned(),
        };
        let number = match field {
            DateField::Day if width > 2 => return shortened(self.weekday()),
            DateField::Month if width > 2 => {
                let index = usize::try_from(self.month.saturating_sub(1)).ok();
                let name = index.and_then(|index| MONTHS.get(index));
                return shortened(name.copied().unwrap_or_default());
            }
            DateField::HalfDay => {
                let name = if self.hour < 12 { "am" } else { "pm" };
                return name.chars().take(width).collect();
            }
            DateField::Year if width < 4 => self.year % 100,
            DateField::Year => return format!("{:04}", self.year),
            DateField::Day => self.day,
            DateField::Month => self.month,
            DateField::Hour => self.hour,
            DateField::HalfDayHour => match self.hour % 12 {
                0 => 12,
                hour => hour,
            },
            DateField::Minute => self.minute,
            DateField::Second => self.second,
        };
        // A year has two digits even when its pattern has one letter.
        if width > 1 || field == DateField::Year {
            format!("{number:02}")
        } else {
            number.to_string()
        }
    }
}

/// Reads the fields of a date.
struct DateReader<'a> {
    /// What has not been read yet.
    rest: &'a str,
}

impl DateReader<'_> {
    /// Skips spaces and the marks between fields.
    fn skip_marks(&mut self) {
        self.rest = self
            .rest
            .trim_start_matches(|character: char| !character.is_alphanumeric());
    }

    /// Takes a number of up to `max_digits` digits.
    fn number(&mut self, max_digits: usize) -> Option<u32> {
        let digits = self.rest.bytes().take_while(u8::is_ascii_digit).count();
        let (number, rest) = self.rest.split_at_checked(digits.min(max_digits))?;
        self.rest = rest;
        number.parse().ok()
    }

    /// Takes a year of four digits, or of two for one close to 2000.
    fn year(&mut self) -> Option<u32> {
        let before = self.rest.len();
        let year = self.number(4)?;
        match before.saturating_sub(self.rest.len()) {
            2 if year < 50 => year.checked_add(2000),
            2 => year.checked_add(1900),
            4 => Some(year),
            _ => None,
        }
    }

    /// Takes a word.
    fn word(&mut self) -> &str {
        let end = self.rest.find(|character: char| !character.is_alphabetic());
        let (word, rest) = self.rest.split_at(end.unwrap_or(self.rest.len()));
        self.rest = rest;
        word
    }

    /// Takes one of `names`, or at least its first three letters, and returns its position.
    fn name(&mut self, names: &[&str]) -> Option<u32> {
        let word = self.word();
        if word.len() < 3 {
            return None;
        }
        let position = names.iter().position(|name| {
            let start = name.get(..word.len());
            start.is_some_and(|start| start.eq_ignore_ascii_case(word))
        })?;
        u32::try_from(position).ok()
    }

    /// Takes the half of the day, and returns whether it is the second.
    fn half_day(&mut self) -> Option<bool> {
        match self.word().to_ascii_lowercase().as_str() {
            "a" | "am" => Some(false),
            "p" | "pm" => Some(true),
            _ => None,
        }
    }
}
