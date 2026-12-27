//! Calls the app makes, and zone files it may find, that the fixed record does not cover.
//!
//! `library` is what the file that declares this module tests. The expected values are those of
//! `chrono` 0.4.46: these same tests passed with it as `library`.
use super::library::{DateTime, Duration, FixedOffset, Local, LocalResult, Utc};
use super::library::{TimeZone as _, Timelike as _};
use std::cmp::Ordering;
use std::time::{Duration as StdDuration, SystemTime};

fn utc(seconds: i64, nanos: u32) -> DateTime<Utc> {
    DateTime::from_timestamp(seconds, nanos).unwrap()
}

fn read(text: &str) -> DateTime<FixedOffset> {
    DateTime::parse_from_rfc3339(text).unwrap()
}

#[test]
fn milliseconds_of_an_instant() {
    let at = utc(1_798_296_807, 123_999_999);
    assert_eq!(at.timestamp_millis(), 1_798_296_807_123);
    // Rounded down, also before 1970.
    assert_eq!(utc(-1, 999_999_999).timestamp_millis(), -1);
    assert_eq!(utc(-2, 500_000_000).timestamp_millis(), -1500);
}

#[test]
fn instant_from_milliseconds() {
    for (millis, expected) in [
        (1_798_296_807_123, Some("2026-12-26T14:53:27.123+00:00")),
        (-1500, Some("1969-12-31T23:59:58.500+00:00")),
        (i64::MAX, None),
    ] {
        let found = DateTime::from_timestamp_millis(millis).map(|at| at.to_rfc3339());
        assert_eq!(found.as_deref(), expected, "{millis}");
    }
}

#[test]
fn milliseconds_in_a_zone() {
    let somewhere = read("2026-01-01T00:00:00-03:00");
    for (millis, expected) in [
        (1_798_296_807_123, Some("2026-12-26T11:53:27.123-03:00")),
        (-1500, Some("1969-12-31T20:59:58.500-03:00")),
        (i64::MAX, None),
    ] {
        let found = match somewhere.offset().timestamp_millis_opt(millis) {
            LocalResult::Single(at) => Some(at.to_rfc3339()),
            LocalResult::Ambiguous(..) => panic!("ambiguous: {millis}"),
            LocalResult::None => None,
        };
        assert_eq!(found.as_deref(), expected, "{millis}");
    }
}

#[test]
fn days_before_a_date() {
    // In UTC it is already the 27th.
    const LATE: &str = "2026-12-26T23:30:00-03:00";
    for (at, span, expected) in [
        (LATE, Duration::days(0), "2026-12-26"),
        (LATE, Duration::days(26), "2026-11-30"),
        ("2024-03-01T00:00:00Z", Duration::days(1), "2024-02-29"),
        ("1969-12-31T12:00:00Z", Duration::days(365), "1968-12-31"),
        // Only whole days count.
        ("2026-12-26T00:00:00Z", Duration::hours(47), "2026-12-25"),
    ] {
        let date = read(at).date_naive() - span;
        assert_eq!(date.format("%Y-%m-%d").to_string(), expected, "{at}");
    }
}

/// In steps of 100 nanoseconds: the clock of Windows holds no less.
#[test]
fn instant_from_system_time() {
    let epoch = SystemTime::UNIX_EPOCH;
    let after = epoch + StdDuration::new(1_798_296_807, 123_456_700);
    let expected = "2026-12-26T14:53:27.123456700+00:00";
    assert_eq!(DateTime::<Utc>::from(after).to_rfc3339(), expected);
    let before = epoch - StdDuration::from_millis(1500);
    let expected = "1969-12-31T23:59:58.500+00:00";
    assert_eq!(DateTime::<Utc>::from(before).to_rfc3339(), expected);
}

#[test]
fn system_time_from_an_instant() {
    let epoch = SystemTime::UNIX_EPOCH;
    let after = epoch + StdDuration::new(1_798_296_807, 123_456_700);
    assert_eq!(SystemTime::from(utc(1_798_296_807, 123_456_700)), after);
    let before = epoch - StdDuration::from_millis(1500);
    assert_eq!(SystemTime::from(utc(-2, 500_000_000)), before);
}

#[test]
fn replaced_nanoseconds() {
    let at = read("2026-12-26T14:53:27.900-03:00");
    for (nanos, expected) in [
        (0, Some("2026-12-26T14:53:27-03:00")),
        (123_456_789, Some("2026-12-26T14:53:27.123456789-03:00")),
        (2_000_000_000, None),
    ] {
        let found = at.with_nanosecond(nanos).map(|at| at.to_rfc3339());
        assert_eq!(found.as_deref(), expected, "{nanos}");
    }
}

/// The nanoseconds count when two instants are compared.
#[test]
fn instants_within_a_second() {
    let (first, last) = (utc(0, 1), utc(0, 2));
    assert!(first != last);
    assert!(first < last);
    assert_eq!(first.cmp(&last), Ordering::Less);
    assert_eq!(first.max(last), last);
    assert_eq!(last, utc(0, 2));
}

#[test]
fn now_is_the_time_of_the_system() {
    let before = DateTime::<Utc>::from(SystemTime::now());
    let in_utc = Utc::now();
    let in_local = Local::now().with_timezone(&Utc);
    let after = DateTime::<Utc>::from(SystemTime::now());
    let in_order = [before, in_utc, in_local, after];
    assert!(in_order.is_sorted(), "{in_order:?}");
}

/// The system time zone is one for each process, so each case runs in its own.
#[cfg(unix)]
mod system_zone {
    use super::super::library::{DateTime, Local, LocalResult, TimeZone as _};
    use super::super::CHILD;
    use std::panic::{catch_unwind, resume_unwind};
    use std::process::Command;

    /// Runs only this test again, with that `TZ` or without it.
    fn run_again(test: &str, setting: Option<&str>, child: &str) {
        let mut command = Command::new(std::env::current_exe().unwrap());
        command.args(["--exact", &format!("fixed_values::system_zone::{test}")]);
        command.env_remove("TZ").env(CHILD, child);
        if let Some(setting) = setting {
            command.env("TZ", setting);
        }
        let run = command.output().unwrap();
        let text = String::from_utf8_lossy(&run.stdout);
        // A name that matches no test also exits with 0.
        let passed = run.status.success() && text.contains("1 passed");
        assert!(passed, "TZ={setting:?}\n{text}");
    }

    /// The same, with `TZ` naming a new file with these bytes.
    fn run_with_file(test: &str, bytes: &[u8]) {
        let folder = env!("CARGO_TARGET_TMPDIR");
        let file = format!("{folder}/{test}-{}.tzif", std::process::id());
        std::fs::write(&file, bytes).unwrap();
        let run = catch_unwind(|| run_again(test, Some(&file), "1"));
        // Also after a failure, which is what must be reported.
        let removed = std::fs::remove_file(&file);
        run.unwrap_or_else(|failure| resume_unwind(failure));
        removed.unwrap();
    }

    /// The offset of the system time zone at 2025-07-01T00:00:00Z.
    fn offset() -> i32 {
        let at = DateTime::from_timestamp(1_751_328_000, 0).unwrap();
        at.with_timezone(&Local).offset().local_minus_utc()
    }

    /// The odd offsets are on purpose: no machine has them.
    ///
    /// `WALL_CLOCK_SYSTEM_OFFSET` gives the offset of the machine. Without it, the first two
    /// cases, no `TZ` and `localtime`, check nothing. On a machine in UTC they cannot tell its
    /// zone from the fallback, so CI sets another one on Linux.
    #[test]
    fn the_zone_is_chosen() {
        const TEST: &str = "the_zone_is_chosen";
        let Ok(child) = std::env::var(CHILD) else {
            run_again(TEST, None, "machine");
            run_again(TEST, Some("localtime"), "machine");
            run_again(TEST, Some(""), "0");
            run_again(TEST, Some(":Asia/Kolkata"), "19800");
            run_again(TEST, Some(" <+1234>-12:34 "), "45240");
            // The hour 26 is not accepted: any zone but this one.
            let rule = "<+1234>-12:34<+1334>-13:34,M3.2.0/26,M11.1.0";
            return run_again(TEST, Some(rule), "not 48840");
        };
        match child.as_str() {
            "machine" => {
                if let Ok(expected) = std::env::var("WALL_CLOCK_SYSTEM_OFFSET") {
                    assert_eq!(offset().to_string(), expected, "the zone of the machine");
                }
            }
            "not 48840" => assert_ne!(offset(), 48840),
            expected => assert_eq!(offset().to_string(), expected),
        }
    }

    /// The changes of Sydney in 2025, from a file with a list of changes and no rule after it.
    #[test]
    fn version_1_file() {
        if std::env::var_os(CHILD).is_none() {
            // A later version starts with the whole content of version 1. Only its number differs.
            let mut file = include_bytes!("../fixtures/sydney-full.tzif").to_vec();
            let second = file.windows(4).rposition(|bytes| bytes == b"TZif");
            file.truncate(second.unwrap());
            file[4] = 0;
            return run_with_file("version_1_file", &file);
        }
        let offsets = |month, day, hour, minute| {
            let offset = |at: DateTime<Local>| at.offset().local_minus_utc();
            match Local.with_ymd_and_hms(2025, month, day, hour, minute, 0) {
                LocalResult::Single(at) => vec![offset(at)],
                LocalResult::Ambiguous(first, second) => vec![offset(first), offset(second)],
                LocalResult::None => vec![],
            }
        };
        assert_eq!(offsets(4, 6, 2, 30), [36000, 39600]);
        // A change that comes from a rule would skip this one.
        assert_eq!(offsets(10, 5, 2, 0), [36000]);
        assert_eq!(offsets(10, 5, 2, 30), [0; 0]);
        assert_eq!(offsets(10, 5, 3, 0), [39600]);
    }

    /// The file is cut short the first time it is read, and complete later.
    #[test]
    fn a_bad_first_read_is_corrected() {
        let complete = include_bytes!("../fixtures/sydney-compact.tzif");
        if std::env::var_os(CHILD).is_none() {
            let half = &complete[..complete.len() / 2];
            return run_with_file("a_bad_first_read_is_corrected", half);
        }
        // The zone of the machine, or UTC.
        offset();
        std::fs::write(std::env::var("TZ").unwrap(), complete).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(1100));
        // `chrono` keeps a zone for each thread and corrects it only in a new one.
        assert_eq!(std::thread::spawn(offset).join().unwrap(), 36000);
    }
}

/// From an instant to local time.
///
/// Windows has no `TZ`: CI sets the zone of the machine and names it in the variable. In any
/// other zone, or without the variable, this checks nothing.
#[cfg(windows)]
#[test]
fn windows_local_time() {
    let zone = std::env::var("WALL_CLOCK_WINDOWS_ZONE").unwrap_or_default();
    let cases: &[(i64, u32, i32)] = match zone.as_str() {
        "Pacific Standard Time" => &[
            // March 2006, by the rules of that year. By later ones it is already summer time.
            (1_142_856_000, 0, -28800),
            (1_741_514_399, 999_999_999, -28800),
            (1_741_514_400, 0, -25200),
            (1_762_073_999, 999_999_999, -25200),
            (1_762_074_000, 0, -28800),
        ],
        // It changes a millisecond before midnight.
        "Pacific SA Standard Time" => &[
            (1_743_908_399, 998_999_999, -10800),
            (1_743_908_399, 999_000_000, -14400),
            (1_757_217_599, 998_999_999, -14400),
            (1_757_217_599, 999_000_000, -10800),
        ],
        // Without changes.
        "Argentina Standard Time" => &[(1_767_225_600, 0, -10800), (1_782_864_000, 0, -10800)],
        _ => return println!("no values for this zone"),
    };
    for &(seconds, nanos, expected) in cases {
        let at = utc(seconds, nanos).with_timezone(&Local);
        assert_eq!(at.offset().local_minus_utc(), expected, "{seconds} {nanos}");
    }
}
