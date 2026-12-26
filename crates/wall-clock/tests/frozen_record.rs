//! Compares this crate with a fixed record of what `chrono` 0.4.46 writes and computes.
//!
//! The rows of `fixtures/*.tsv` come from the real `chrono`. A failure here means that the app
//! writes another text, or that a Loop runs at another time: correct the crate, not the record.
#[cfg(unix)]
use std::process::Command;
use std::time::Duration as StdDuration;
use wall_clock as library;
use wall_clock::{DateTime, Duration, FixedOffset, Local, NaiveDateTime, SecondsFormat, Utc, Zone};
use wall_clock::{LocalResult, TimeZone as _};

mod fixed_values;

const STAMP: &str = "%Y%m%d-%H%M%S";
const PATTERNS: [&str; 10] = [
    STAMP,
    "%Y%m%d-%H%M%SZ",
    "%Y%m%dT%H%M%SZ",
    "%Y%m%d_%H%M%S",
    "%Y-%m-%d %H:%M:%S%.3f",
    "%Y-%m-%d %H:%M:%S%:z",
    "%H:%M:%S%.3f",
    "%Y",
    "%m",
    "%d",
];

/// The rows of a file, split in columns. The count is fixed: an empty file must not pass.
fn rows(file: &'static str, count: usize) -> Vec<Vec<&'static str>> {
    let mut lines = file.lines();
    assert_eq!(lines.next(), Some("# chrono 0.4.46"));
    let rows: Vec<Vec<&str>> = lines.map(|line| line.split('\t').collect()).collect();
    assert_eq!(rows.len(), count);
    rows
}

fn number<T: std::str::FromStr<Err: std::fmt::Debug>>(text: &str) -> T {
    text.parse().unwrap()
}

/// The columns of `text.tsv` after the instant and the offset.
fn texts<Tz: Zone>(at: DateTime<Tz>) -> Vec<String> {
    let json = serde_json::to_string(&at).unwrap();
    let json = json.strip_prefix('"').unwrap().strip_suffix('"').unwrap();
    let mut texts = vec![
        at.to_rfc3339(),
        json.into(),
        at.to_rfc3339_opts(SecondsFormat::Secs, true),
        at.to_rfc3339_opts(SecondsFormat::Millis, true),
        at.to_rfc3339_opts(SecondsFormat::Nanos, true),
        at.to_rfc3339_opts(SecondsFormat::Nanos, false),
        format!("{at}"),
        format!("{at:?}"),
    ];
    texts.extend(PATTERNS.map(|pattern| at.format(pattern).to_string()));
    texts
}

/// A `FixedOffset` has no public constructor: it comes from a text.
fn fixed_offset(seconds: i32) -> FixedOffset {
    let sign = if seconds < 0 { '-' } else { '+' };
    let minutes = seconds.abs() / 60;
    let text = format!(
        "2026-01-01T00:00:00{sign}{:02}:{:02}",
        minutes / 60,
        minutes % 60
    );
    let offset = DateTime::parse_from_rfc3339(&text).unwrap().offset();
    assert_eq!(offset.local_minus_utc(), seconds);
    offset
}

#[test]
fn written_text_matches_the_record() {
    for row in rows(include_str!("fixtures/text.tsv"), 92) {
        let at = DateTime::from_timestamp(number(row[0]), number(row[1])).unwrap();
        let written = match number(row[2]) {
            0 => texts(at),
            offset => texts(at.with_timezone(&fixed_offset(offset))),
        };
        assert_eq!(written, row[3..], "{row:?}");
    }
}

#[test]
fn read_text_matches_the_record() {
    for row in rows(include_str!("fixtures/parse.tsv"), 42) {
        let (reader, text, expected) = (row[0], row[1], &row[2..]);
        if reader == "stamp" {
            let read = NaiveDateTime::parse_from_str(text, STAMP);
            assert_eq!([if read.is_ok() { "OK" } else { "E" }], expected, "{text}");
            continue;
        }
        assert_eq!(reader, "rfc3339");
        let read = DateTime::parse_from_rfc3339(text).ok();
        let in_utc = read.map(|at| at.with_timezone(&Utc));
        assert_eq!(text.parse::<DateTime<Utc>>().ok(), in_utc, "{text}");
        let json = serde_json::to_string(text).unwrap();
        let from_json = serde_json::from_str::<DateTime<Utc>>(&json).ok();
        assert_eq!(from_json, in_utc, "{text}");
        let found = match read.zip(in_utc) {
            Some((at, in_utc)) => {
                // The year may be out of the range of the zone data: it must not panic.
                assert!(!texts(in_utc.with_timezone(&Local)).is_empty());
                vec![
                    at.timestamp().to_string(),
                    at.to_rfc3339_opts(SecondsFormat::Nanos, false),
                    in_utc.to_rfc3339_opts(SecondsFormat::Millis, true),
                ]
            }
            None => vec!["E".into()],
        };
        assert_eq!(found, expected, "{text}");
    }
}

/// What the user accepted to be unlike `chrono`.
#[test]
fn accepted_differences() {
    let leap_second = DateTime::parse_from_rfc3339("2026-12-26T23:59:60Z").unwrap();
    assert_eq!(leap_second.to_rfc3339(), "2026-12-26T23:59:59+00:00");
    let json = r#""+10000-01-01T00:59:59Z""#;
    assert!(serde_json::from_str::<DateTime<Utc>>(json).is_err());
    for stamp in ["20261226-235960", "2026122-145327"] {
        assert!(NaiveDateTime::parse_from_str(stamp, STAMP).is_err());
    }
}

#[test]
fn duration_arithmetic() {
    let millis = Duration::milliseconds;
    for (span, seconds, milliseconds) in [
        (Duration::days(1), 86_400, 86_400_000),
        (Duration::hours(-2), -7200, -7_200_000),
        (Duration::minutes(3), 180, 180_000),
        (Duration::seconds(90), 90, 90_000),
        (millis(1999), 1, 1999),
        (millis(-1500), -1, -1500),
        (-millis(1500), -1, -1500),
        (Duration::microseconds(1999), 0, 1),
        (Duration::microseconds(-1999), 0, -1),
        (Duration::default(), 0, 0),
    ] {
        let found = (span.num_seconds(), span.num_milliseconds());
        assert_eq!(found, (seconds, milliseconds), "{span:?}");
    }

    let std_span = StdDuration::from_millis(1500);
    assert_eq!(millis(1500).to_std(), Ok(std_span));
    assert_eq!(Duration::from_std(std_span), Ok(millis(1500)));
    assert!(millis(-1).to_std().is_err());
    assert!(Duration::from_std(StdDuration::from_secs(u64::MAX)).is_err());

    let a: DateTime<Utc> = "2024-02-28T23:59:59.900Z".parse().unwrap();
    let sum = a + millis(200);
    assert_eq!(sum.to_rfc3339(), "2024-02-29T00:00:00.100+00:00");
    let difference = a - Duration::days(59);
    assert_eq!(difference.to_rfc3339(), "2023-12-31T23:59:59.900+00:00");
    assert_eq!(a - (a + millis(1500)), millis(-1500));
    assert!(a < a + millis(1));
    let elsewhere = DateTime::parse_from_rfc3339("2024-02-28T20:59:59.900-03:00").unwrap();
    assert!(a == elsewhere);
    assert_eq!(a.checked_add_signed(millis(i64::MAX)), None);
    assert_eq!(a.checked_sub_signed(millis(i64::MAX)), None);
}

/// A reading such as `2025-03-09T02:00:00`, resolved in the system time zone.
fn resolve(reading: &str) -> LocalResult<DateTime<Local>> {
    let fields: Vec<u32> = reading.split(['-', 'T', ':']).map(number).collect();
    let [year, month, day, hour, minute, second] = fields[..] else {
        panic!("not a reading: {reading}");
    };
    Local.with_ymd_and_hms(year as i32, month, day, hour, minute, second)
}

/// Set in a process that this file started again: the zone it checks.
#[cfg(unix)]
const CHILD: &str = "WALL_CLOCK_CHILD";

/// Runs only this test again, in a process with that `TZ`. Returns what it printed if it failed.
#[cfg(unix)]
fn run_again(test: &str, zone: &str, setting: &str) -> Option<String> {
    let run = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", test])
        .env("TZ", setting)
        .env(CHILD, zone)
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&run.stdout);
    // A name that matches no test also exits with 0.
    let passed = run.status.success() && text.contains("1 passed");
    (!passed).then(|| format!("TZ={setting}\n{text}"))
}

/// The system time zone is one for each process, so each zone is checked in its own.
#[cfg(unix)]
fn in_each_zone(test: &str, rows: &[Vec<&str>], check: fn(&[&str])) {
    if let Ok(zone) = std::env::var(CHILD) {
        let of_zone = rows.iter().filter(|row| row[0] == zone);
        return of_zone.for_each(|row| check(row));
    }
    let mut zones: Vec<&str> = rows.iter().map(|row| row[0]).collect();
    zones.dedup();
    let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures");
    let failures = zones.into_iter().filter_map(|zone| {
        if zone.starts_with("sydney-") {
            run_again(test, zone, &format!("{folder}/{zone}.tzif"))
        } else {
            run_again(test, zone, zone)
        }
    });
    // Every zone that failed, not only the first one.
    let failures: Vec<String> = failures.collect();
    assert!(failures.is_empty(), "{}", failures.concat());
}

#[cfg(unix)]
#[test]
fn local_readings_match_the_record() {
    let rows = rows(include_str!("fixtures/readings.tsv"), 168);
    in_each_zone("local_readings_match_the_record", &rows, |row| {
        let found = match resolve(row[1]) {
            LocalResult::Single(at) => format!("S:{}", at.timestamp()),
            LocalResult::Ambiguous(first, second) => {
                format!("A:{},{}", first.timestamp(), second.timestamp())
            }
            LocalResult::None => "N".into(),
        };
        assert_eq!(found, row[2], "{row:?}");
    });
}

#[cfg(all(unix, feature = "cron"))]
#[test]
fn schedules_match_the_record() {
    let rows = rows(include_str!("fixtures/schedules.tsv"), 1020);
    in_each_zone("schedules_match_the_record", &rows, |row| {
        let parser = croner::parser::CronParser::builder()
            .sloppy_ranges(true)
            .build();
        let cron = parser.parse(row[1]).unwrap();
        let from = DateTime::from_timestamp(number(row[2]), 0).unwrap();
        let from = from.with_timezone(&Local);
        let next = cron.find_next_occurrence(&from, false).unwrap();
        let previous = cron.find_previous_occurrence(&from, true).unwrap();
        let found = [next, previous].map(|at| at.timestamp().to_string());
        assert_eq!(found, row[3..], "{row:?}");
    });
}

/// A zone file that is gone or cut short when it is read again leaves the zone as it was, in
/// every thread. A complete one is used, also if it is another zone.
#[cfg(unix)]
#[test]
fn a_failed_reread_keeps_the_zone() {
    if std::env::var_os(CHILD).is_none() {
        let folder = env!("CARGO_TARGET_TMPDIR");
        let file = format!("{folder}/reread-{}.tzif", std::process::id());
        std::fs::write(&file, include_bytes!("fixtures/sydney-compact.tzif")).unwrap();
        let failure = run_again("a_failed_reread_keeps_the_zone", "reread", &file);
        // The child leaves another zone, or none if it failed early.
        let _ = std::fs::remove_file(&file);
        return assert!(failure.is_none(), "{}", failure.unwrap());
    }
    let file = std::env::var("TZ").unwrap();
    let offset = || {
        let at = DateTime::from_timestamp(1_751_328_000, 0).unwrap();
        at.with_timezone(&Local).offset().local_minus_utc()
    };
    let expect = |expected: i32, file_is: &str| {
        std::thread::sleep(StdDuration::from_millis(1100));
        assert_eq!(offset(), expected, "{file_is}, same thread");
        // This one never read the zone.
        let in_new_thread = std::thread::spawn(offset).join().unwrap();
        assert_eq!(in_new_thread, expected, "{file_is}, new thread");
    };
    assert_eq!(offset(), 36000, "complete");
    let bytes = std::fs::read(&file).unwrap();
    std::fs::remove_file(&file).unwrap();
    expect(36000, "missing");
    std::fs::write(&file, &bytes[..bytes.len() / 2]).unwrap();
    expect(36000, "cut short");
    std::fs::copy("/usr/share/zoneinfo/Asia/Kolkata", &file).unwrap();
    expect(19800, "another zone");
}

/// The zone the system names, used when `TZ` names none, stays when it cannot be read again.
///
/// `chrono` does not do this: a new thread changes to UTC. The process opens files until the
/// system allows no more, so every read fails and nothing in the machine changes.
///
/// Known limit: on a machine in UTC, to keep the zone and to fall back to UTC look the same. CI
/// sets another zone on Linux and gives its offset in `WALL_CLOCK_SYSTEM_OFFSET`. On macOS this
/// runs in CI but cannot tell them apart; the code is the same.
#[cfg(unix)]
#[test]
fn a_zone_the_system_names_is_kept() {
    if std::env::var_os(CHILD).is_none() {
        // Some machines allow a billion open files. This limit is only for the child.
        let run = Command::new("sh")
            .args(["-c", "ulimit -n 64 && exec \"$0\" \"$@\""])
            .arg(std::env::current_exe().unwrap())
            .args(["--exact", "a_zone_the_system_names_is_kept"])
            .env("TZ", "Not/A_Zone")
            .env(CHILD, "1")
            .output()
            .unwrap();
        let text = String::from_utf8_lossy(&run.stdout);
        // A name that matches no test also exits with 0.
        return assert!(run.status.success() && text.contains("1 passed"), "{text}");
    }
    let offset = || {
        std::thread::sleep(StdDuration::from_millis(1100));
        let at = DateTime::from_timestamp(1_751_328_000, 0).unwrap();
        at.with_timezone(&Local).offset().local_minus_utc()
    };
    let named = offset();
    if let Ok(expected) = std::env::var("WALL_CLOCK_SYSTEM_OFFSET") {
        assert_eq!(named.to_string(), expected, "the zone of the machine");
    }
    let open = || std::fs::File::open("/dev/null").ok();
    let held: Vec<_> = std::iter::from_fn(open).collect();
    let kept = offset();
    drop(held);
    assert_eq!(kept, named);
}

/// Windows has no `TZ`: CI sets the zone of the machine and names it in the variable.
#[cfg(windows)]
#[test]
fn windows_pacific_readings() {
    use LocalResult::{Ambiguous, None as Skipped, Single};
    let zone = std::env::var("WALL_CLOCK_WINDOWS_ZONE");
    if zone.as_deref() != Ok("Pacific Standard Time") {
        println!("not the Pacific zone");
        return;
    }
    for (reading, expected) in [
        ("2025-03-09T02:00:00", Single(-28800)),
        ("2025-03-09T02:30:00", Skipped),
        ("2025-03-09T03:00:00", Single(-25200)),
        ("2025-11-02T01:30:00", Ambiguous(-25200, -28800)),
        ("2025-11-02T02:00:00", Ambiguous(-25200, -28800)),
        ("2025-11-02T02:00:01", Single(-28800)),
    ] {
        let offset = |at: DateTime<Local>| at.offset().local_minus_utc();
        let found = match resolve(reading) {
            Single(at) => Single(offset(at)),
            Ambiguous(first, second) => Ambiguous(offset(first), offset(second)),
            Skipped => Skipped,
        };
        assert_eq!(found, expected, "{reading}");
    }
}
