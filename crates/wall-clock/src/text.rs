//! The text formats of a moment: RFC 3339 and the `strftime` patterns the app uses.
use crate::civil::Civil;
use std::fmt::{self, Write as _};

/// What a text shows: a wall-clock reading, its fraction and its offset in seconds.
#[derive(Clone, Copy)]
pub(crate) struct Moment {
    pub(crate) civil: Civil,
    pub(crate) nanos: u32,
    pub(crate) offset: i32,
}

/// How many digits the fraction of a second has. Digits are cut, never rounded.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SecondsFormat {
    Secs,
    Millis,
    Micros,
    Nanos,
    /// The shortest of the others that is exact.
    AutoSi,
}

/// A text that is not a date and time in the expected format.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ParseError;

impl fmt::Display for ParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("input is not a valid date and time")
    }
}

impl std::error::Error for ParseError {}

pub(crate) fn rfc3339(at: Moment, precision: SecondsFormat, use_z: bool) -> String {
    let mut out = date_and_time(at, precision, 'T');
    if use_z && at.offset == 0 {
        out.push('Z');
    } else {
        out += &offset_to_the_minute(at.offset);
    }
    out
}

pub(crate) fn date_and_time(at: Moment, precision: SecondsFormat, separator: char) -> String {
    let c = at.civil;
    let mut out = year(c.year);
    out += &format!("-{:02}-{:02}{separator}", c.month, c.day);
    out += &format!("{:02}:{:02}:{:02}", c.hour, c.minute, c.second);
    out += &fraction(at.nanos, precision);
    out
}

fn year(year: i32) -> String {
    if (0..=9999).contains(&year) {
        format!("{year:04}")
    } else {
        format!("{year:+05}")
    }
}

fn fraction(nanos: u32, precision: SecondsFormat) -> String {
    match precision {
        SecondsFormat::Secs => String::new(),
        SecondsFormat::Millis => format!(".{:03}", nanos / 1_000_000),
        SecondsFormat::Micros => format!(".{:06}", nanos / 1000),
        SecondsFormat::Nanos => format!(".{nanos:09}"),
        SecondsFormat::AutoSi => {
            let exact = if nanos == 0 {
                SecondsFormat::Secs
            } else if nanos.is_multiple_of(1_000_000) {
                SecondsFormat::Millis
            } else if nanos.is_multiple_of(1000) {
                SecondsFormat::Micros
            } else {
                SecondsFormat::Nanos
            };
            fraction(nanos, exact)
        }
    }
}

/// RFC 3339 has no seconds in an offset: they round to the nearest minute, but never to 24:00,
/// which nobody can read back.
fn offset_to_the_minute(offset: i32) -> String {
    let minutes = ((offset.unsigned_abs() + 30) / 60).min(24 * 60 - 1);
    format!("{}{:02}:{:02}", sign(offset), minutes / 60, minutes % 60)
}

/// `Display` and `Debug` show the seconds that offsets had before standard time.
pub(crate) fn offset_to_the_second(offset: i32) -> String {
    let seconds = offset.unsigned_abs();
    let (hours, minutes) = (seconds / 3600, seconds / 60 % 60);
    let mut out = format!("{}{hours:02}:{minutes:02}", sign(offset));
    if !seconds.is_multiple_of(60) {
        out += &format!(":{:02}", seconds % 60);
    }
    out
}

fn sign(offset: i32) -> char {
    if offset < 0 {
        '-'
    } else {
        '+'
    }
}

/// A date, or a date and time, ready to print with a `strftime` pattern.
///
/// An unknown code is a [`fmt::Error`], and so is a time code when there is only a date.
pub struct Formatted<'a> {
    civil: Civil,
    /// Nanoseconds and offset; `None` for a date.
    clock: Option<(u32, i32)>,
    pattern: &'a str,
}

impl<'a> Formatted<'a> {
    pub(crate) fn moment(at: Moment, pattern: &'a str) -> Self {
        Self {
            civil: at.civil,
            clock: Some((at.nanos, at.offset)),
            pattern,
        }
    }

    pub(crate) fn date(civil: Civil, pattern: &'a str) -> Self {
        Self {
            civil,
            clock: None,
            pattern,
        }
    }

    /// Writes the code at the start of `code` and returns what follows it.
    fn write_code(&self, code: &'a str, out: &mut String) -> Result<&'a str, fmt::Error> {
        if let Some(rest) = code.strip_prefix(".3f") {
            let (nanos, _) = self.clock.ok_or(fmt::Error)?;
            *out += &fraction(nanos, SecondsFormat::Millis);
            return Ok(rest);
        }
        if let Some(rest) = code.strip_prefix(":z") {
            let (_, offset) = self.clock.ok_or(fmt::Error)?;
            *out += &offset_to_the_minute(offset);
            return Ok(rest);
        }
        let (name, rest) = code.split_at_checked(1).ok_or(fmt::Error)?;
        let two_digits = match name {
            "Y" => {
                *out += &year(self.civil.year);
                return Ok(rest);
            }
            "m" => self.civil.month,
            "d" => self.civil.day,
            "H" if self.clock.is_some() => self.civil.hour,
            "M" if self.clock.is_some() => self.civil.minute,
            "S" if self.clock.is_some() => self.civil.second,
            _ => return Err(fmt::Error),
        };
        write!(out, "{two_digits:02}")?;
        Ok(rest)
    }
}

impl fmt::Display for Formatted<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut out = String::new();
        let mut rest = self.pattern;
        while let Some((literal, code)) = rest.split_once('%') {
            out += literal;
            rest = self.write_code(code, &mut out)?;
        }
        out += rest;
        f.pad(&out)
    }
}

/// The text still to be read.
struct Reader<'a>(&'a [u8]);

impl Reader<'_> {
    /// Exactly `count` digits.
    fn digits(&mut self, count: usize) -> Result<u32, ParseError> {
        let (head, tail) = self.0.split_at_checked(count).ok_or(ParseError)?;
        if !head.iter().all(u8::is_ascii_digit) {
            return Err(ParseError);
        }
        self.0 = tail;
        Ok(number(head.iter()))
    }

    fn one_of(&mut self, allowed: &[u8]) -> Result<u8, ParseError> {
        let (first, tail) = self.0.split_first().ok_or(ParseError)?;
        if !allowed.contains(first) {
            return Err(ParseError);
        }
        self.0 = tail;
        Ok(*first)
    }

    /// An optional fraction of a second, in nanoseconds. From the tenth digit on it is ignored.
    fn fraction(&mut self) -> Result<u32, ParseError> {
        let Some(after_point) = self.0.strip_prefix(b".") else {
            return Ok(0);
        };
        let len = after_point
            .iter()
            .take_while(|b| b.is_ascii_digit())
            .count();
        if len == 0 {
            return Err(ParseError);
        }
        let (digits, tail) = after_point.split_at(len);
        self.0 = tail;
        Ok(number(digits.iter().chain(&[b'0'; 9]).take(9)))
    }

    /// `Z`, or a sign, hours and minutes. The sign may be U+2212, the typographic minus.
    fn offset(&mut self) -> Result<i32, ParseError> {
        let sign = if let Some(tail) = self.0.strip_prefix("\u{2212}".as_bytes()) {
            self.0 = tail;
            b'-'
        } else {
            self.one_of(b"Zz+-")?
        };
        if matches!(sign, b'Z' | b'z') {
            return Ok(0);
        }
        let hours = self.digits(2)?;
        self.one_of(b":")?;
        let minutes = self.digits(2)?;
        if hours > 23 || minutes > 59 {
            return Err(ParseError);
        }
        let seconds = (hours * 3600 + minutes * 60) as i32;
        Ok(if sign == b'-' { -seconds } else { seconds })
    }

    fn end(&self) -> Result<(), ParseError> {
        if self.0.is_empty() {
            Ok(())
        } else {
            Err(ParseError)
        }
    }
}

fn number<'a>(digits: impl Iterator<Item = &'a u8>) -> u32 {
    digits.fold(0, |value, digit| value * 10 + u32::from(digit - b'0'))
}

/// Strict RFC 3339, with the leniencies of `chrono`.
pub(crate) fn parse_rfc3339(text: &str) -> Result<Moment, ParseError> {
    let mut reader = Reader(text.as_bytes());
    let year = reader.digits(4)? as i32;
    reader.one_of(b"-")?;
    let month = reader.digits(2)?;
    reader.one_of(b"-")?;
    let day = reader.digits(2)?;
    reader.one_of(b"Tt ")?;
    let hour = reader.digits(2)?;
    reader.one_of(b":")?;
    let minute = reader.digits(2)?;
    reader.one_of(b":")?;
    let second = match reader.digits(2)? {
        // A leap second reads as the last ordinary one.
        60 => 59,
        second => second,
    };
    let nanos = reader.fraction()?;
    let offset = reader.offset()?;
    reader.end()?;
    let civil = Civil::new(year, month, day, hour, minute, second).ok_or(ParseError)?;
    Ok(Moment {
        civil,
        nanos,
        offset,
    })
}

/// Only the fixed-width pattern of the task journal: any other one is an error.
pub(crate) fn parse_stamp(text: &str, pattern: &str) -> Result<Civil, ParseError> {
    if pattern != "%Y%m%d-%H%M%S" {
        return Err(ParseError);
    }
    let mut reader = Reader(text.as_bytes());
    let year = reader.digits(4)? as i32;
    let month = reader.digits(2)?;
    let day = reader.digits(2)?;
    reader.one_of(b"-")?;
    let hour = reader.digits(2)?;
    let minute = reader.digits(2)?;
    let second = reader.digits(2)?;
    reader.end()?;
    Civil::new(year, month, day, hour, minute, second).ok_or(ParseError)
}
