use std::fmt;
use std::ops::Neg;

pub(crate) const NANOS_PER_SECOND: i128 = 1_000_000_000;
const NANOS_PER_MILLI: i128 = 1_000_000;
const MAX_NANOS: i128 = i64::MAX as i128 * NANOS_PER_MILLI;

/// A signed span of time in nanoseconds, bounded to +/- `i64::MAX` milliseconds.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Duration(i128);

pub type TimeDelta = Duration;

/// A span that does not fit the type it was converted to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OutOfRangeError;

impl fmt::Display for OutOfRangeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("duration is out of range for the target type")
    }
}

impl std::error::Error for OutOfRangeError {}

impl Duration {
    pub(crate) fn from_nanos(nanos: i128) -> Option<Self> {
        (-MAX_NANOS..=MAX_NANOS)
            .contains(&nanos)
            .then_some(Self(nanos))
    }

    pub(crate) fn nanos(self) -> i128 {
        self.0
    }

    fn of_seconds(count: i64, seconds: i128) -> Self {
        Self::from_nanos(i128::from(count) * seconds * NANOS_PER_SECOND)
            .expect("Duration out of bounds")
    }

    /// # Panics
    /// Like every constructor from a count, if the span is out of bounds.
    pub fn days(count: i64) -> Self {
        Self::of_seconds(count, 86_400)
    }

    pub fn hours(count: i64) -> Self {
        Self::of_seconds(count, 3600)
    }

    pub fn minutes(count: i64) -> Self {
        Self::of_seconds(count, 60)
    }

    pub fn seconds(count: i64) -> Self {
        Self::of_seconds(count, 1)
    }

    pub fn milliseconds(count: i64) -> Self {
        Self::from_nanos(i128::from(count) * NANOS_PER_MILLI).expect("Duration out of bounds")
    }

    pub fn microseconds(count: i64) -> Self {
        Self(i128::from(count) * 1000)
    }

    pub fn from_std(span: std::time::Duration) -> Result<Self, OutOfRangeError> {
        i128::try_from(span.as_nanos())
            .ok()
            .and_then(Self::from_nanos)
            .ok_or(OutOfRangeError)
    }

    /// Fails for negative spans.
    pub fn to_std(self) -> Result<std::time::Duration, OutOfRangeError> {
        let seconds = u64::try_from(self.0.div_euclid(NANOS_PER_SECOND))
            .ok()
            .ok_or(OutOfRangeError)?;
        let nanos = self.0.rem_euclid(NANOS_PER_SECOND) as u32;
        Ok(std::time::Duration::new(seconds, nanos))
    }

    /// Whole seconds, cut toward zero.
    pub fn num_seconds(self) -> i64 {
        (self.0 / NANOS_PER_SECOND) as i64
    }

    /// Whole milliseconds, cut toward zero.
    pub fn num_milliseconds(self) -> i64 {
        (self.0 / NANOS_PER_MILLI) as i64
    }
}

impl Neg for Duration {
    type Output = Self;

    fn neg(self) -> Self {
        Self(-self.0)
    }
}
