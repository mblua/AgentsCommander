//! Lets `croner` search for the runs of a Loop on this crate's instants.
use crate::civil::{Civil, DAY};
use crate::datetime::DateTime;
use crate::duration::{Duration, NANOS_PER_SECOND};
use crate::zone::{LocalResult, Zone};
use croner::errors::CronError;
use croner::time::{CivilDate, CivilDateTime, CivilTime, CronDateTime, Resolution, Weekday};
use std::cmp::Ordering;

impl<Tz: Zone> CronDateTime for DateTime<Tz> {
    fn to_civil(&self) -> CivilDateTime {
        let civil = self.civil();
        CivilDateTime::new(
            CivilDate::from_parts_unchecked(civil.year, civil.month, civil.day),
            CivilTime::from_parts_unchecked(civil.hour, civil.minute, civil.second),
        )
    }

    fn civil_weekday(&self) -> Weekday {
        // 1970-01-01 was a Thursday.
        let days = self.civil().unix_seconds().div_euclid(DAY) + 4;
        Weekday::from_days_from_sunday(days.rem_euclid(7) as u32)
    }

    fn resolve_civil(&self, civil: CivilDateTime) -> Result<Resolution<Self>, CronError> {
        let (date, time) = (civil.date(), civil.time());
        let civil = Civil::new(
            date.year(),
            date.month(),
            date.day(),
            time.hour(),
            time.minute(),
            time.second(),
        )
        .ok_or(CronError::InvalidDate)?;
        Ok(match Self::from_civil(civil, 0, self.zone) {
            LocalResult::Single(at) => Resolution::Single(at),
            // In the order of the zone, which on Linux and macOS is not the one `croner` asks
            // for. `chrono` does the same, and Loops run by it.
            LocalResult::Ambiguous(first, second) => Resolution::Ambiguous(first, second),
            LocalResult::None => Resolution::Gap,
        })
    }

    fn checked_add_seconds(&self, seconds: i64) -> Option<Self> {
        let span = Duration::from_nanos(i128::from(seconds) * NANOS_PER_SECOND)?;
        self.checked_add_signed(span)
    }

    fn cmp_instant(&self, other: &Self) -> Ordering {
        self.cmp(other)
    }
}
