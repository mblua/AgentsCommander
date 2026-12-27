//! The clock changes of one year, as Windows describes them, and what they make of an instant
//! or a reading. Pure arithmetic, so that every system can test it.
use crate::civil::{Civil, DAY};
use crate::zone::LocalResult;

/// One change of offset.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Change {
    /// What the clock shows when it changes, still with the offset `before`.
    pub(crate) at: Civil,
    /// Milliseconds past `at`. Some zones change at 23:59:59.999: rounded, a midnight Loop
    /// would run a second early.
    pub(crate) millis: u32,
    pub(crate) before: i32,
    pub(crate) after: i32,
}

impl Change {
    /// The reading of the change, in milliseconds as if it were UTC.
    fn local_millis(&self) -> i64 {
        self.at.unix_seconds() * 1000 + i64::from(self.millis)
    }

    fn unix_millis(&self) -> i64 {
        self.local_millis() - i64::from(self.before) * 1000
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct AnnualRule {
    /// The offset of a year without changes.
    fixed: i32,
    /// In the order of their readings.
    changes: [Option<Change>; 2],
}

impl AnnualRule {
    pub(crate) fn new(fixed: i32, mut changes: [Option<Change>; 2]) -> Self {
        changes.sort_by_key(|change| change.map(|change| change.local_millis()));
        Self { fixed, changes }
    }

    fn first_offset(&self) -> i32 {
        let first = self.changes.iter().flatten().next();
        first.map_or(self.fixed, |change| change.before)
    }

    pub(crate) fn offset_at(&self, unix_seconds: i64, nanos: u32) -> i32 {
        let instant = unix_seconds * 1000 + i64::from(nanos / 1_000_000);
        let mut offset = self.first_offset();
        for change in self.changes.iter().flatten() {
            if change.unix_millis() <= instant {
                offset = change.after;
            }
        }
        offset
    }

    /// The rules of `chrono` on Windows: both ends of a repeated or skipped range belong to it,
    /// and the offset before the change goes first. On Linux and macOS the order is the reverse.
    pub(crate) fn offsets_for(&self, civil: Civil) -> LocalResult<i32> {
        let reading = civil.unix_seconds() * 1000;
        let mut offset = self.first_offset();
        for change in self.changes.iter().flatten() {
            let (before, after) = (change.before, change.after);
            let start = change.local_millis();
            let end = start + i64::from(after - before) * 1000;
            if reading < start.min(end) {
                return LocalResult::Single(before);
            }
            if reading <= start.max(end) {
                return if after < before {
                    LocalResult::Ambiguous(before, after)
                } else if after == before || reading == start {
                    LocalResult::Single(before)
                } else if reading == end {
                    LocalResult::Single(after)
                } else {
                    LocalResult::None
                };
            }
            offset = after;
        }
        LocalResult::Single(offset)
    }
}

/// The day of the month of the `nth` weekday, where 0 is Sunday. The fifth is the last one: the
/// fourth, in a month without a fifth.
pub(crate) fn nth_weekday(year: i32, month: u32, weekday: u32, nth: u32) -> Option<u32> {
    if weekday > 6 || !(1..=5).contains(&nth) {
        return None;
    }
    let date = |day| Civil::new(year, month, day, 0, 0, 0);
    // 1970-01-01 was a Thursday.
    let first_weekday = (date(1)?.unix_seconds().div_euclid(DAY) + 4).rem_euclid(7) as u32;
    let day = 1 + (weekday + 7 - first_weekday) % 7 + 7 * (nth - 1);
    Some(if date(day).is_some() { day } else { day - 7 })
}

#[cfg(test)]
mod tests;
