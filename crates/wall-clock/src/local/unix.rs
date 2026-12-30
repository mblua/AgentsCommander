//! The system time zone on Linux and macOS: found, read and applied as `chrono` does.
//!
//! Known difference: with `TZ=right/<zone>`, whose files count leap seconds, `chrono` takes
//! them off when it goes from an instant to local time and this module does not. For 27 seconds
//! after each change of offset, the local time differs.
use crate::civil::Civil;
use crate::zone::LocalResult;
use jiff::tz::{AmbiguousOffset, Offset, TimeZone};
use jiff::Timestamp;
use std::path::Path;
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

const FOLDERS: [&str; 4] = [
    "/usr/share/zoneinfo",
    "/share/zoneinfo",
    "/etc/zoneinfo",
    "/usr/share/lib/zoneinfo",
];
const REREAD_AFTER: Duration = Duration::from_secs(1);

/// The zone in use and when it was last read. One for the whole process: a Loop may be checked
/// on any thread, and a new thread must not start without the zone the others kept.
static CURRENT: Mutex<Option<(Instant, SystemZone)>> = Mutex::new(None);

/// Where a zone was found. An earlier step wins over a later one.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Step {
    /// `TZ`, or `/etc/localtime` without it.
    Setting,
    /// The file of the zone the system names.
    Name,
    /// UTC, for want of a zone.
    Fallback,
}

#[derive(Clone)]
struct SystemZone {
    step: Step,
    rules: TimeZone,
    /// The last change the file lists. Later ones come from the rule at its end.
    listed_until: i64,
}

impl SystemZone {
    /// The zone in use, read again once a second.
    ///
    /// `chrono` also looks every second, but reads the file again only if `TZ` or the date of
    /// `/etc/localtime` changed. Here, new time zone data applies at once.
    ///
    /// A file that is missing or cut short at that moment must not move a Loop, so a zone from
    /// a later step than the current one is ignored. The next reread tries again.
    fn current() -> Self {
        let mut current = CURRENT.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some((read_at, zone)) = &*current
            && read_at.elapsed() < REREAD_AFTER
        {
            return zone.clone();
        }
        let found = Self::find();
        let zone = match current.take() {
            Some((_, previous)) if previous.step < found.step => previous,
            _ => found,
        };
        *current = Some((Instant::now(), zone.clone()));
        zone
    }

    /// Not `TimeZone::try_system`: it picks another zone when `/etc/localtime` is missing or
    /// when `TZ` is `posix/...`, `right/...` or in lower case.
    fn find() -> Self {
        let setting = std::env::var("TZ").ok();
        Self::from_setting(setting.as_deref().unwrap_or("localtime"))
            .or_else(Self::from_name)
            .unwrap_or_else(|| Self::from_rule(Step::Fallback, TimeZone::UTC))
    }

    fn from_setting(setting: &str) -> Option<Self> {
        if setting.is_empty() {
            return Some(Self::from_rule(Step::Setting, TimeZone::UTC));
        }
        if setting == "localtime" {
            return Self::from_file(Step::Setting, Path::new("/etc/localtime"));
        }
        let (name, may_be_rule) = match setting.strip_prefix(':') {
            Some(name) => (name, false),
            None => (setting, true),
        };
        // Joining an absolute path gives that path.
        let mut paths = FOLDERS.iter().map(|folder| Path::new(folder).join(name));
        if let Some(path) = paths.find(|path| path.exists()) {
            return Self::from_file(Step::Setting, &path);
        }
        let rule = name.trim_ascii();
        if !may_be_rule || !has_plain_hours(rule) {
            return None;
        }
        let rules = TimeZone::posix(rule).ok()?;
        Some(Self::from_rule(Step::Setting, rules))
    }

    fn from_name() -> Option<Self> {
        let name = iana_time_zone::get_timezone().ok()?;
        Self::from_file(Step::Name, &Path::new(FOLDERS[0]).join(name))
    }

    fn from_file(step: Step, path: &Path) -> Option<Self> {
        let bytes = std::fs::read(path).ok()?;
        let rules = TimeZone::tzif("", &bytes).ok()?;
        // A version 1 file has no rule at its end: it lists every change.
        let listed_until = if bytes.get(4) == Some(&0) {
            i64::MAX
        } else {
            last_listed_change(&bytes).unwrap_or(i64::MIN)
        };
        Some(Self {
            step,
            rules,
            listed_until,
        })
    }

    fn from_rule(step: Step, rules: TimeZone) -> Self {
        Self {
            step,
            rules,
            listed_until: i64::MIN,
        }
    }

    fn offset_at(&self, unix_seconds: i64) -> Offset {
        self.rules.to_offset(timestamp(unix_seconds))
    }

    /// `local` is a reading, in seconds as if it were UTC.
    fn offsets_for(&self, local: i64) -> AmbiguousOffset {
        let reading = Offset::UTC.to_datetime(timestamp(local));
        self.rules.to_ambiguous_timestamp(reading).offset()
    }

    /// Whether `chrono` skips even the first reading of a gap.
    ///
    /// It does for a change that comes from the rule and not from the list, if the new offset is
    /// still in force at the next New Year: in the southern hemisphere.
    fn skips_gap_start(&self, civil: Civil, before: Offset, after: Offset) -> bool {
        let new_year = Civil {
            year: civil.year + 1,
            month: 1,
            day: 1,
            hour: 0,
            minute: 0,
            second: 0,
        };
        let change = civil.unix_seconds() - i64::from(before.seconds());
        change > self.listed_until && self.offset_at(new_year.unix_seconds()) == after
    }
}

/// `chrono` takes only changes at an hour from 0 to 24, without a sign; `jiff` takes more.
fn has_plain_hours(rule: &str) -> bool {
    rule.split('/').skip(1).all(|time| {
        let digits = time.bytes().take_while(u8::is_ascii_digit).count();
        time[..digits].parse::<u32>().is_ok_and(|hour| hour <= 24)
    })
}

/// The last time in the list of changes of a time zone file (RFC 9636).
///
/// From version 2 on, the file has two blocks, each after a header. The first is for 32-bit
/// times; the second starts with the list of 64-bit times.
fn last_listed_change(file: &[u8]) -> Option<i64> {
    const HEADER: usize = 44;
    let counts = |header: usize| -> Option<[usize; 6]> {
        let mut counts = [0; 6];
        let (fields, _) = file.get(header + 20..header + HEADER)?.as_chunks();
        for (count, field) in counts.iter_mut().zip(fields) {
            *count = u32::from_be_bytes(*field) as usize;
        }
        Some(counts)
    };
    let [ut, std, leap, time, kind, chars] = counts(0)?;
    let second = HEADER + time * 5 + kind * 6 + chars + leap * 8 + std + ut;
    let [_, _, _, listed, _, _] = counts(second)?;
    let last = second + HEADER + listed.checked_sub(1)? * 8;
    let bytes = file.get(last..last + 8)?;
    Some(i64::from_be_bytes(bytes.try_into().ok()?))
}

/// `jiff` ends in the year 9999. Past it, the last known offset stands.
fn timestamp(unix_seconds: i64) -> Timestamp {
    let accepted = Timestamp::MIN.as_second()..=Timestamp::MAX.as_second();
    let unix_seconds = unix_seconds.clamp(*accepted.start(), *accepted.end());
    Timestamp::from_second(unix_seconds).expect("clamped to the accepted range")
}

pub(crate) fn offset_at(unix_seconds: i64, _nanos: u32) -> i32 {
    SystemZone::current().offset_at(unix_seconds).seconds()
}

/// The rules of `chrono`, which decide when a Loop runs on a day whose clock changes.
///
/// The first reading after a repeated range still counts as repeated, and the first one of a
/// gap is valid, with the offset before the change, unless the zone skips it.
pub(crate) fn offsets_for(civil: Civil) -> LocalResult<i32> {
    use AmbiguousOffset::{Fold, Gap, Unambiguous};
    let zone = SystemZone::current();
    let local = civil.unix_seconds();
    match (zone.offsets_for(local), zone.offsets_for(local - 1)) {
        (Fold { before, after }, _) | (_, Fold { before, after }) => {
            // The smaller offset is the later instant. It looks like a mistake, but it is the
            // order `chrono` gives on Linux and macOS, and Loops run by it: do not swap it.
            let (before, after) = (before.seconds(), after.seconds());
            LocalResult::Ambiguous(before.min(after), before.max(after))
        }
        (Unambiguous { offset }, _) => LocalResult::Single(offset.seconds()),
        (Gap { before, after }, Unambiguous { .. })
            if !zone.skips_gap_start(civil, before, after) =>
        {
            LocalResult::Single(before.seconds())
        }
        (Gap { .. }, _) => LocalResult::None,
    }
}
