//! Instants shown in a zone, and the dates and readings taken from them.
use crate::civil::{Civil, DAY, INSTANTS};
use crate::duration::{Duration, NANOS_PER_SECOND};
use crate::text::{self, Formatted, Moment, ParseError, SecondsFormat};
use crate::zone::{FixedOffset, LocalResult, Utc, Zone};
use std::borrow::Borrow;
use std::cmp::Ordering;
use std::fmt;
use std::ops::{Add, AddAssign, Sub};
use std::str::FromStr;
use std::time::SystemTime;

/// An instant and the zone it is shown in.
///
/// Comparing, ordering and subtracting use the instant only.
#[derive(Clone, Copy)]
pub struct DateTime<Tz: Zone> {
    /// Unix seconds, rounded down, within [`INSTANTS`].
    seconds: i64,
    /// Nanoseconds past `seconds`, below one second.
    nanos: u32,
    /// Seconds east of UTC.
    offset: i32,
    pub(crate) zone: Tz,
}

impl<Tz: Zone> DateTime<Tz> {
    /// Every checked way to make an instant ends here.
    fn with_offset(
        seconds: i64,
        nanos: u32,
        zone: Tz,
        offset: impl FnOnce() -> i32,
    ) -> Option<Self> {
        let in_range = INSTANTS.contains(&seconds) && i128::from(nanos) < NANOS_PER_SECOND;
        in_range.then(|| Self {
            seconds,
            nanos,
            offset: offset(),
            zone,
        })
    }

    fn from_parts(seconds: i64, nanos: u32, zone: Tz) -> Option<Self> {
        Self::with_offset(seconds, nanos, zone, || zone.offset_at(seconds, nanos))
    }

    fn from_unix_nanos(total: i128, zone: Tz) -> Option<Self> {
        let seconds = i64::try_from(total.div_euclid(NANOS_PER_SECOND)).ok()?;
        Self::from_parts(seconds, total.rem_euclid(NANOS_PER_SECOND) as u32, zone)
    }

    /// Keeps the offset that resolved the reading. Asked again, a zone could give another one
    /// for a repeated hour, and `croner` checks that the reading comes back.
    pub(crate) fn from_civil(civil: Civil, nanos: u32, zone: Tz) -> LocalResult<Self> {
        let at = |offset: i32| {
            let seconds = civil.unix_seconds() - i64::from(offset);
            Self::with_offset(seconds, nanos, zone, || offset)
        };
        match zone.offsets_for(civil) {
            LocalResult::Single(offset) => at(offset).map(LocalResult::Single),
            LocalResult::Ambiguous(first, second) => at(first)
                .zip(at(second))
                .map(|(first, second)| LocalResult::Ambiguous(first, second)),
            LocalResult::None => None,
        }
        .unwrap_or(LocalResult::None)
    }

    pub(crate) fn now_in(zone: Tz) -> Self {
        Self::from_unix_nanos(system_unix_nanos(SystemTime::now()), zone)
            .expect("system clock out of range")
    }

    fn unix_nanos(&self) -> i128 {
        i128::from(self.seconds) * NANOS_PER_SECOND + i128::from(self.nanos)
    }

    /// What a clock in this zone shows. Total, also when the offset leaves the accepted years.
    pub(crate) fn civil(&self) -> Civil {
        Civil::from_unix(self.seconds + i64::from(self.offset))
    }

    fn moment(&self) -> Moment {
        Moment {
            civil: self.civil(),
            nanos: self.nanos,
            offset: self.offset,
        }
    }

    pub fn timestamp(&self) -> i64 {
        self.seconds
    }

    pub fn timestamp_millis(&self) -> i64 {
        self.seconds * 1000 + i64::from(self.nanos / 1_000_000)
    }

    pub fn timestamp_nanos_opt(&self) -> Option<i64> {
        i64::try_from(self.unix_nanos()).ok()
    }

    pub fn with_timezone<T: Zone>(&self, zone: &T) -> DateTime<T> {
        DateTime {
            seconds: self.seconds,
            nanos: self.nanos,
            offset: zone.offset_at(self.seconds, self.nanos),
            zone: *zone,
        }
    }

    pub fn signed_duration_since<T: Zone>(self, earlier: impl Borrow<DateTime<T>>) -> Duration {
        Duration::from_nanos(self.unix_nanos() - earlier.borrow().unix_nanos())
            .expect("the accepted instants are closer than the longest duration")
    }

    pub fn checked_add_signed(self, span: Duration) -> Option<Self> {
        Self::from_unix_nanos(self.unix_nanos() + span.nanos(), self.zone)
    }

    pub fn checked_sub_signed(self, span: Duration) -> Option<Self> {
        self.checked_add_signed(-span)
    }

    pub fn offset(&self) -> FixedOffset {
        FixedOffset(self.offset)
    }

    pub fn date_naive(&self) -> NaiveDate {
        NaiveDate((self.seconds + i64::from(self.offset)).div_euclid(DAY))
    }

    /// The shortest exact fraction, and always a numeric offset.
    pub fn to_rfc3339(&self) -> String {
        self.to_rfc3339_opts(SecondsFormat::AutoSi, false)
    }

    pub fn to_rfc3339_opts(&self, precision: SecondsFormat, use_z: bool) -> String {
        text::rfc3339(self.moment(), precision, use_z)
    }

    pub fn format<'a>(&self, pattern: &'a str) -> Formatted<'a> {
        Formatted::moment(self.moment(), pattern)
    }
}

impl DateTime<Utc> {
    pub const UNIX_EPOCH: Self = Self {
        seconds: 0,
        nanos: 0,
        offset: 0,
        zone: Utc,
    };

    pub fn from_timestamp(seconds: i64, nanos: u32) -> Option<Self> {
        Self::from_parts(seconds, nanos, Utc)
    }

    pub fn from_timestamp_millis(millis: i64) -> Option<Self> {
        Self::from_unix_nanos(i128::from(millis) * 1_000_000, Utc)
    }

    pub fn from_timestamp_nanos(nanos: i64) -> Self {
        Self::from_unix_nanos(i128::from(nanos), Utc).expect("every i64 of nanoseconds is in range")
    }
}

impl DateTime<FixedOffset> {
    pub fn parse_from_rfc3339(text: &str) -> Result<Self, ParseError> {
        let read = text::parse_rfc3339(text)?;
        let seconds = read.civil.unix_seconds() - i64::from(read.offset);
        Self::from_parts(seconds, read.nanos, FixedOffset(read.offset)).ok_or(ParseError)
    }
}

impl Utc {
    pub fn now() -> DateTime<Self> {
        DateTime::now_in(Self)
    }
}

/// Making a `DateTime` from a zone.
pub trait TimeZone: Zone {
    fn with_ymd_and_hms(
        &self,
        year: i32,
        month: u32,
        day: u32,
        hour: u32,
        minute: u32,
        second: u32,
    ) -> LocalResult<DateTime<Self>> {
        match Civil::new(year, month, day, hour, minute, second) {
            Some(civil) => DateTime::from_civil(civil, 0, *self),
            None => LocalResult::None,
        }
    }

    fn timestamp_millis_opt(&self, millis: i64) -> LocalResult<DateTime<Self>> {
        match DateTime::from_unix_nanos(i128::from(millis) * 1_000_000, *self) {
            Some(at) => LocalResult::Single(at),
            None => LocalResult::None,
        }
    }
}

impl<Tz: Zone> TimeZone for Tz {}

/// Reading and replacing the seconds a clock shows.
pub trait Timelike: Sized {
    fn second(&self) -> u32;
    fn nanosecond(&self) -> u32;
    fn with_second(&self, second: u32) -> Option<Self>;
    fn with_nanosecond(&self, nanosecond: u32) -> Option<Self>;
}

impl<Tz: Zone> Timelike for DateTime<Tz> {
    fn second(&self) -> u32 {
        self.civil().second
    }

    fn nanosecond(&self) -> u32 {
        self.nanos
    }

    fn with_second(&self, second: u32) -> Option<Self> {
        if second > 59 {
            return None;
        }
        let civil = Civil {
            second,
            ..self.civil()
        };
        single(Self::from_civil(civil, self.nanos, self.zone))
    }

    fn with_nanosecond(&self, nanosecond: u32) -> Option<Self> {
        single(Self::from_civil(self.civil(), nanosecond, self.zone))
    }
}

/// Like `chrono`, a replaced field that leaves a repeated reading has no answer.
fn single<T>(result: LocalResult<T>) -> Option<T> {
    match result {
        LocalResult::Single(value) => Some(value),
        LocalResult::Ambiguous(..) | LocalResult::None => None,
    }
}

impl<A: Zone, B: Zone> PartialEq<DateTime<B>> for DateTime<A> {
    fn eq(&self, other: &DateTime<B>) -> bool {
        self.unix_nanos() == other.unix_nanos()
    }
}

impl<Tz: Zone> Eq for DateTime<Tz> {}

impl<A: Zone, B: Zone> PartialOrd<DateTime<B>> for DateTime<A> {
    fn partial_cmp(&self, other: &DateTime<B>) -> Option<Ordering> {
        Some(self.unix_nanos().cmp(&other.unix_nanos()))
    }
}

impl<Tz: Zone> Ord for DateTime<Tz> {
    fn cmp(&self, other: &Self) -> Ordering {
        self.unix_nanos().cmp(&other.unix_nanos())
    }
}

impl<Tz: Zone> Add<Duration> for DateTime<Tz> {
    type Output = Self;

    fn add(self, span: Duration) -> Self {
        self.checked_add_signed(span)
            .expect("`DateTime + Duration` overflowed")
    }
}

impl<Tz: Zone> AddAssign<Duration> for DateTime<Tz> {
    fn add_assign(&mut self, span: Duration) {
        *self = *self + span;
    }
}

impl<Tz: Zone> Sub<Duration> for DateTime<Tz> {
    type Output = Self;

    fn sub(self, span: Duration) -> Self {
        self.checked_sub_signed(span)
            .expect("`DateTime - Duration` overflowed")
    }
}

impl<Tz: Zone> Sub for DateTime<Tz> {
    type Output = Duration;

    fn sub(self, earlier: Self) -> Duration {
        self.signed_duration_since(earlier)
    }
}

/// Like `chrono`, `Display` and `Debug` ignore width and fill.
impl<Tz: Zone> fmt::Display for DateTime<Tz> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let text = text::date_and_time(self.moment(), SecondsFormat::AutoSi, ' ');
        write!(f, "{text} {}", Tz::suffix(self.offset))
    }
}

impl<Tz: Zone> fmt::Debug for DateTime<Tz> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let text = text::date_and_time(self.moment(), SecondsFormat::AutoSi, 'T');
        let suffix = Tz::suffix(self.offset);
        write!(f, "{text}{}", if suffix == "UTC" { "Z" } else { &suffix })
    }
}

impl From<DateTime<FixedOffset>> for DateTime<Utc> {
    fn from(at: DateTime<FixedOffset>) -> Self {
        at.with_timezone(&Utc)
    }
}

impl From<SystemTime> for DateTime<Utc> {
    fn from(at: SystemTime) -> Self {
        Self::from_unix_nanos(system_unix_nanos(at), Utc).expect("system time out of range")
    }
}

impl From<DateTime<Utc>> for SystemTime {
    fn from(at: DateTime<Utc>) -> Self {
        let whole = std::time::Duration::from_secs(at.seconds.unsigned_abs());
        let start = if at.seconds < 0 {
            Self::UNIX_EPOCH - whole
        } else {
            Self::UNIX_EPOCH + whole
        };
        start + std::time::Duration::from_nanos(u64::from(at.nanos))
    }
}

fn system_unix_nanos(at: SystemTime) -> i128 {
    match at.duration_since(SystemTime::UNIX_EPOCH) {
        Ok(after) => after.as_nanos() as i128,
        Err(before) => -(before.duration().as_nanos() as i128),
    }
}

impl FromStr for DateTime<Utc> {
    type Err = ParseError;

    fn from_str(text: &str) -> Result<Self, ParseError> {
        DateTime::parse_from_rfc3339(text).map(Self::from)
    }
}

/// `to_rfc3339`, with `Z` when the offset is zero.
impl<Tz: Zone> serde::Serialize for DateTime<Tz> {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.to_rfc3339_opts(SecondsFormat::AutoSi, true))
    }
}

impl<'de> serde::Deserialize<'de> for DateTime<Utc> {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserializer.deserialize_str(Rfc3339Visitor)
    }
}

struct Rfc3339Visitor;

impl serde::de::Visitor<'_> for Rfc3339Visitor {
    type Value = DateTime<Utc>;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("an RFC 3339 date and time")
    }

    fn visit_str<E: serde::de::Error>(self, text: &str) -> Result<Self::Value, E> {
        text.parse().map_err(E::custom)
    }
}

/// A calendar date without a zone, as days from the Unix epoch.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NaiveDate(i64);

impl NaiveDate {
    pub fn format<'a>(&self, pattern: &'a str) -> Formatted<'a> {
        Formatted::date(Civil::from_unix(self.0 * DAY), pattern)
    }
}

/// Whole days: a part of a day is ignored.
impl Sub<Duration> for NaiveDate {
    type Output = Self;

    fn sub(self, span: Duration) -> Self {
        let days = self.0 - span.num_seconds() / DAY;
        assert!(
            INSTANTS.contains(&(days * DAY)),
            "`NaiveDate - Duration` overflowed"
        );
        Self(days)
    }
}

/// A date and time without a zone.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NaiveDateTime(Civil);

impl NaiveDateTime {
    /// Reads `%Y%m%d-%H%M%S` with 15 characters. Any other pattern is an error.
    pub fn parse_from_str(text: &str, pattern: &str) -> Result<Self, ParseError> {
        text::parse_stamp(text, pattern).map(Self)
    }
}
