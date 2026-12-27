//! A calendar reading without a zone, and its distance from the Unix epoch.
use std::ops::RangeInclusive;

pub(crate) const DAY: i64 = 86_400;
/// The years `chrono` accepts.
const YEARS: RangeInclusive<i32> = -262_143..=262_142;
/// The instants `chrono` accepts, in Unix seconds: those years, read in UTC.
pub(crate) const INSTANTS: RangeInclusive<i64> = {
    let first = days_from_epoch(*YEARS.start(), 1, 1) * DAY;
    let last = days_from_epoch(*YEARS.end(), 12, 31) * DAY + DAY - 1;
    first..=last
};

/// Days from 0000-03-01 to 1970-01-01. Years counted from March end with their leap day.
const EPOCH_FROM_MARCH_0000: i64 = 719_468;
/// The Gregorian calendar repeats every 400 years.
const DAYS_PER_ERA: i64 = 146_097;

/// A proleptic Gregorian date and a time of day, to the second.
///
/// The year is not limited to [`YEARS`]: an offset may carry an accepted instant past them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Civil {
    pub(crate) year: i32,
    pub(crate) month: u32,
    pub(crate) day: u32,
    pub(crate) hour: u32,
    pub(crate) minute: u32,
    pub(crate) second: u32,
}

impl Civil {
    /// `None` if the date or the time does not exist, or the year is not accepted.
    pub(crate) fn new(y: i32, mo: u32, d: u32, h: u32, mi: u32, s: u32) -> Option<Self> {
        let plausible = YEARS.contains(&y)
            && (1..=12).contains(&mo)
            && (1..=31).contains(&d)
            && h < 24
            && mi < 60
            && s < 60;
        let reading = Self {
            year: y,
            month: mo,
            day: d,
            hour: h,
            minute: mi,
            second: s,
        };
        // A day its month does not have, such as February 30, comes back as another date.
        (plausible && Self::from_unix(reading.unix_seconds()) == reading).then_some(reading)
    }

    /// Unix seconds of this reading on a UTC clock.
    pub(crate) fn unix_seconds(self) -> i64 {
        let time = self.hour * 3600 + self.minute * 60 + self.second;
        days_from_epoch(self.year, self.month, self.day) * DAY + i64::from(time)
    }

    /// The reading of a UTC clock. Total for every accepted instant plus any offset.
    pub(crate) fn from_unix(seconds: i64) -> Self {
        let time = seconds.rem_euclid(DAY) as u32;
        let days = seconds.div_euclid(DAY) + EPOCH_FROM_MARCH_0000;
        let era = days.div_euclid(DAYS_PER_ERA);
        let day_of_era = days.rem_euclid(DAYS_PER_ERA);
        let leap_days = day_of_era / 1460 - day_of_era / 36_524 + day_of_era / 146_096;
        let year_of_era = (day_of_era - leap_days) / 365;
        let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
        // Months from March: 0 is March, 11 is February.
        let from_march = (5 * day_of_year + 2) / 153;
        let month = (from_march + 2) % 12 + 1;
        let year = era * 400 + year_of_era + i64::from(month <= 2);
        Self {
            year: year as i32,
            month: month as u32,
            day: (day_of_year - (153 * from_march + 2) / 5 + 1) as u32,
            hour: time / 3600,
            minute: time / 60 % 60,
            second: time % 60,
        }
    }
}

const fn days_from_epoch(year: i32, month: u32, day: u32) -> i64 {
    let year = year as i64 - (month <= 2) as i64;
    let year_of_era = year.rem_euclid(400);
    let from_march = (month as i64 + 9) % 12;
    let day_of_year = (153 * from_march + 2) / 5 + day as i64 - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    year.div_euclid(400) * DAYS_PER_ERA + day_of_era - EPOCH_FROM_MARCH_0000
}
