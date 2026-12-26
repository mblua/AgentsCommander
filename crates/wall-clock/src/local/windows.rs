//! The system time zone on Windows. `TZ` is not read: `chrono` does not read it there either.
use super::annual_rule::{nth_weekday, AnnualRule, Change};
use crate::civil::Civil;
use crate::zone::LocalResult;
use windows_sys::Win32::Foundation::SYSTEMTIME;
use windows_sys::Win32::System::Time::{GetTimeZoneInformationForYear, TIME_ZONE_INFORMATION};

/// A change whose date or time does not exist.
struct Malformed;

pub(crate) fn offset_at(unix_seconds: i64, nanos: u32) -> i32 {
    let year = Civil::from_unix(unix_seconds).year;
    rule_for(year).map_or(0, |rule| rule.offset_at(unix_seconds, nanos))
}

pub(crate) fn offsets_for(civil: Civil) -> LocalResult<i32> {
    match rule_for(civil.year) {
        Some(rule) => rule.offsets_for(civil),
        None => LocalResult::None,
    }
}

/// The rule Windows applies in that year. It follows the user's choice not to adjust for
/// daylight saving time, which the zone of `jiff` ignores.
fn rule_for(year: i32) -> Option<AnnualRule> {
    let accepted = year.clamp(1601, 30_827) as u16;
    // SAFETY: the structure holds only integers, so all zeroes is a valid value.
    let mut info: TIME_ZONE_INFORMATION = unsafe { std::mem::zeroed() };
    // SAFETY: a null zone means the current one, and `info` is valid for writing.
    let found = unsafe { GetTimeZoneInformationForYear(accepted, std::ptr::null(), &mut info) };
    if found == 0 {
        return None;
    }
    let standard = -(info.Bias + info.StandardBias) * 60;
    let daylight = -(info.Bias + info.DaylightBias) * 60;
    let to_standard = change(info.StandardDate, year, daylight, standard).ok()?;
    let to_daylight = change(info.DaylightDate, year, standard, daylight).ok()?;
    Some(AnnualRule::new(standard, [to_standard, to_daylight]))
}

/// `Ok(None)` is a year without that change.
fn change(
    date: SYSTEMTIME,
    year: i32,
    before: i32,
    after: i32,
) -> Result<Option<Change>, Malformed> {
    if date.wYear == 0 && date.wMonth == 0 {
        return Ok(None);
    }
    let at = reading(date, year).ok_or(Malformed)?;
    Ok(Some(Change {
        at,
        millis: date.wMilliseconds.into(),
        before,
        after,
    }))
}

/// The reading of a change, without its milliseconds. `None` if it does not exist.
fn reading(date: SYSTEMTIME, year: i32) -> Option<Civil> {
    if date.wMilliseconds > 999 {
        return None;
    }
    let (month, day) = (date.wMonth.into(), date.wDay.into());
    let (year, day) = if date.wYear == 0 {
        // A rule: `wDay` counts the weekdays of the month.
        let day = nth_weekday(year, month, date.wDayOfWeek.into(), day)?;
        (year, day)
    } else {
        (date.wYear.into(), day)
    };
    let (hour, minute, second) = (date.wHour, date.wMinute, date.wSecond);
    Civil::new(year, month, day, hour.into(), minute.into(), second.into())
}
