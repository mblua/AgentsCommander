//! Compares this crate with the real `chrono`, result by result.
use real_chrono as library;
use real_chrono as theirs;
use real_chrono::{Datelike as _, TimeZone as _, Timelike as _};
use std::fmt::Write as _;
use std::panic::catch_unwind;
#[cfg(unix)]
use std::process::Command;
use std::time::SystemTime;
use wall_clock as ours;
use wall_clock::{TimeZone as _, Timelike as _};

mod fixed_values;

const DAY: i64 = 86_400;
/// 10000-01-01T00:00:00Z.
const YEAR_10000: i64 = 253_402_300_800;
const PATTERNS: [&str; 10] = [
    "%Y%m%d-%H%M%S",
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
const OFFSETS: [&str; 7] = [
    "-03:00", "+05:45", "-03:30", "+01:00", "-00:01", "+23:59", "-23:59",
];

/// xorshift64 with a fixed seed: every run sees the same cases.
struct Random(u64);

impl Random {
    fn new() -> Self {
        Self(0x9E37_79B9_7F4A_7C15)
    }

    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn below(&mut self, end: u64) -> u64 {
        self.next() % end
    }

    fn between(&mut self, start: i64, end: i64) -> i64 {
        start + self.below(end.abs_diff(start)) as i64
    }

    fn pick<T: Copy>(&mut self, from: &[T]) -> T {
        from[self.below(from.len() as u64) as usize]
    }

    /// Nanoseconds with 0, 3, 6 or 9 digits in use.
    fn fraction(&mut self) -> u32 {
        let nanos = self.below(1_000_000_000) as u32;
        let unit = self.pick(&[1_000_000_000, 1_000_000, 1000, 1]);
        nanos / unit * unit
    }
}

/// Evaluates an expression with each crate as `$api` and requires the same result.
macro_rules! same {
    (|$api:ident| $result:expr $(, $label:literal)?) => {{
        let ours = {
            use wall_clock as $api;
            $result
        };
        let theirs = {
            use real_chrono as $api;
            $result
        };
        assert_eq!(ours, theirs $(, $label)?);
    }};
}

type OurUtc = ours::DateTime<ours::Utc>;
type TheirUtc = theirs::DateTime<theirs::Utc>;

fn both(seconds: i64, nanos: u32) -> (OurUtc, TheirUtc) {
    (
        ours::DateTime::from_timestamp(seconds, nanos).unwrap(),
        theirs::DateTime::from_timestamp(seconds, nanos).unwrap(),
    )
}

fn first_and_last() -> (i64, i64) {
    (TheirUtc::MIN_UTC.timestamp(), TheirUtc::MAX_UTC.timestamp())
}

/// Within a day of the two extremes, `chrono` itself panics writing some texts with an offset.
fn offset_fits(seconds: i64) -> bool {
    let (first, last) = first_and_last();
    (first + DAY..=last - DAY).contains(&seconds)
}

/// Half in the years 68 to 9891; the other half over the whole range, around the year 10000 and
/// at the two extremes.
fn instants(count: usize) -> Vec<(i64, u32)> {
    let start_of = |year| {
        let at = theirs::Utc.with_ymd_and_hms(year, 1, 1, 0, 0, 0);
        at.unwrap().timestamp()
    };
    let common = (start_of(68), start_of(9892));
    let (first, last) = first_and_last();
    let mut random = Random::new();
    let mut found = vec![(first, 0), (last, 999_999_999), (first, 1), (last, 0)];
    while found.len() < count {
        let (start, end) = match found.len() % 8 {
            0..=3 => common,
            4 | 5 => (first, last),
            6 => (YEAR_10000 - DAY, YEAR_10000 + DAY),
            _ => random.pick(&[(first, first + DAY), (last - DAY, last)]),
        };
        found.push((random.between(start, end), random.fraction()));
    }
    found
}

/// Every text of an instant. The first 18 are columns of `text.tsv`, in its order.
macro_rules! texts {
    ($krate:ident, $at:expr) => {{
        use $krate::SecondsFormat::{AutoSi, Micros, Millis, Nanos, Secs};
        let at = $at;
        let mut texts = vec![
            at.to_rfc3339(),
            serde_json::to_string(&at).unwrap(),
            at.to_rfc3339_opts(Secs, true),
            at.to_rfc3339_opts(Millis, true),
            at.to_rfc3339_opts(Nanos, true),
            at.to_rfc3339_opts(Nanos, false),
            format!("{at}"),
            format!("{at:?}"),
        ];
        texts.extend(PATTERNS.map(|pattern| at.format(pattern).to_string()));
        texts.extend([
            format!("{at:>60}|{at:<60?}|"),
            format!("{:>40}|{:04}|", at.format("%Y%m%d-%H%M%S"), at.format("%m")),
            format!("{:*^30.12}", at.format("%Y-%m-%d %H:%M:%S%.3f")),
            at.to_rfc3339_opts(Micros, true),
            at.to_rfc3339_opts(AutoSi, true),
        ]);
        texts.extend([Secs, Millis, Micros, AutoSi].map(|p| at.to_rfc3339_opts(p, false)));
        texts
    }};
}

fn our_texts<Tz: ours::Zone>(at: ours::DateTime<Tz>) -> Vec<String> {
    texts!(ours, at)
}

fn their_texts<Tz: theirs::TimeZone>(at: &theirs::DateTime<Tz>) -> Vec<String>
where
    Tz::Offset: std::fmt::Display,
{
    texts!(theirs, at)
}

/// The same offset in both crates. Ours has no public constructor: it comes from a text.
fn offsets(text: &str) -> (ours::FixedOffset, theirs::FixedOffset) {
    let text = format!("2026-01-01T00:00:00{text}");
    (
        ours::DateTime::parse_from_rfc3339(&text).unwrap().offset(),
        *theirs::DateTime::parse_from_rfc3339(&text)
            .unwrap()
            .offset(),
    )
}

#[test]
fn written_text_matches_chrono() {
    let mut random = Random::new();
    let offsets = OFFSETS.map(offsets);
    for (seconds, nanos) in instants(20_000) {
        let (our, their) = both(seconds, nanos);
        assert_eq!(our_texts(our), their_texts(&their), "{seconds} {nanos}");
        let (our_offset, their_offset) = random.pick(&offsets);
        let (our_shown, their_shown) = (
            our.with_timezone(&our_offset),
            their.with_timezone(&their_offset),
        );
        // Written before the comparison: ours may not panic, not even at the extremes.
        let our_shown = our_texts(our_shown);
        if offset_fits(seconds) {
            assert_eq!(our_shown, their_texts(&their_shown), "{their_shown:?}");
        } else {
            assert_eq!(our_shown[0], their_shown.to_rfc3339());
        }
        // Only the patterns of a date: any code of the time is an error in both.
        for pattern in ["%Y/%m/%d", "%Y", "%H", "%.3f", "%:z"] {
            same!(|api| {
                let at = api::DateTime::from_timestamp(seconds, nanos).unwrap();
                let mut text = String::new();
                let result = write!(text, "{}", at.date_naive().format(pattern));
                result.map(|()| text)
            });
        }
    }
    let (our, _) = both(0, 0);
    for pattern in ["%y", "%.6f", "%z", "%%", "%", "%.3", "%:", "%\u{e9}"] {
        assert!(write!(String::new(), "{}", our.format(pattern)).is_err());
    }
}

/// Seconds, nanoseconds and offset.
macro_rules! shown {
    ($at:expr) => {{
        let at = $at;
        // `chrono` keeps a leap second as nanoseconds past the ordinary one.
        let nanos = at.nanosecond() % 1_000_000_000;
        (at.timestamp(), nanos, at.offset().local_minus_utc())
    }};
}

/// What a text says, or `None` if it is rejected.
macro_rules! reading {
    ($krate:ident, $text:expr) => {
        $krate::DateTime::parse_from_rfc3339($text)
            .ok()
            .map(|at| shown!(at))
    };
}

#[test]
fn strict_parse_matches_chrono() {
    const SEEDS: [&str; 14] = [
        "2026-12-26T14:53:27Z",
        "2026-12-26T14:53:27.123456789+00:00",
        "2026-12-26t14:53:27z",
        "2026-12-26 14:53:27-03:30",
        "2026-12-26T14:53:27.1234567890123+05:45",
        "2026-12-26T14:53:60Z",
        "2026-12-26T14:53:60.123Z",
        "0000-01-01T00:00:00Z",
        "9999-12-31T23:59:59.999999999Z",
        "2026-12-26T14:53:27\u{2212}03:00",
        "2026-12-26T14:53:27+00:60",
        "2026-12-26T14:53:27-00:00",
        "2026-12-26T14:53:27+23:59",
        "2026-12-26T14:53:27+24:00",
    ];
    let alphabet: Vec<char> = "0123456789-+:.,TtZz \u{2212}\u{e9}".chars().collect();
    let mut random = Random::new();
    let mut accepted = 0;
    for case in 0..60_000 {
        let mut text: Vec<char> = SEEDS[case % SEEDS.len()].chars().collect();
        // The first round is the seeds themselves.
        let changes = if case < SEEDS.len() {
            0
        } else {
            1 + random.below(2)
        };
        for _ in 0..changes {
            let at = random.below(text.len() as u64) as usize;
            match random.below(3) {
                0 => text[at] = random.pick(&alphabet),
                1 => text.insert(at, random.pick(&alphabet)),
                _ => {
                    text.remove(at);
                }
            }
        }
        let text: String = text.into_iter().collect();
        let their = reading!(theirs, &text);
        assert_eq!(reading!(ours, &text), their, "{text:?}");
        accepted += u32::from(their.is_some());
    }
    assert!((3000..50_000).contains(&accepted), "{accepted} accepted");
}

/// Everything a duration says of itself.
macro_rules! facts {
    ($span:expr) => {{
        let span = $span;
        let whole = (span.num_seconds(), span.num_milliseconds());
        (whole, span.to_std().ok())
    }};
}

/// Everything an instant says of itself.
macro_rules! instant {
    ($at:expr) => {{
        let at = $at;
        let whole = (at.timestamp(), at.timestamp_millis());
        (whole, at.timestamp_nanos_opt(), at.nanosecond())
    }};
}

#[test]
fn arithmetic_matches_chrono() {
    let mut random = Random::new();
    let instants = instants(20_000);
    for &(seconds, nanos) in &instants {
        // Spans of every size, both signs: from microseconds to longer than the whole range.
        let shift = random.below(64);
        let count = random.next().cast_signed() >> shift;
        let unit = random.below(3);
        let (other_seconds, other_nanos) = random.pick(&instants);
        same!(
            |api| {
                let at = api::DateTime::from_timestamp(seconds, nanos).unwrap();
                let span = match unit {
                    0 => api::Duration::microseconds(count),
                    1 => api::Duration::milliseconds(count.max(-i64::MAX)),
                    _ => api::Duration::seconds(count / 1000),
                };
                let sum = at.checked_add_signed(span).map(|at| instant!(at));
                let difference = at.checked_sub_signed(span).map(|at| instant!(at));
                let spans = [facts!(span), facts!(-span)];
                let other = api::DateTime::from_timestamp(other_seconds, other_nanos).unwrap();
                let order = (facts!(at - other), at.cmp(&other), at == other);
                (instant!(at), spans, sum, difference, order)
            },
            "{seconds} {nanos}, {unit} {count}, {other_seconds} {other_nanos}"
        );
    }
    constructors_match(&mut random);
    replaced_fields_match(&mut random);
    calendar_readings_match(&mut random);
    system_times_match(&mut random);
    limits_match();
}

fn constructors_match(random: &mut Random) {
    let edges = [i64::MIN, -i64::MAX, i64::MAX];
    let counts = (0..200).map(|_| random.between(-1_000_000, 1_000_000));
    for count in counts.chain(edges) {
        same!(
            |api| [
                api::Duration::days,
                api::Duration::hours,
                api::Duration::minutes,
                api::TimeDelta::seconds,
                api::Duration::milliseconds,
                api::Duration::microseconds,
            ]
            .map(|make| catch_unwind(|| facts!(make(count))).ok()),
            "{count}"
        );
    }
    same!(|api| facts!(api::Duration::default()));
    let longest = std::time::Duration::from_millis(i64::MAX as u64);
    let nano = std::time::Duration::from_nanos(1);
    for span in [nano, longest, longest + nano, std::time::Duration::MAX] {
        same!(|api| api::Duration::from_std(span).ok().map(|span| facts!(span)));
    }
}

fn replaced_fields_match(random: &mut Random) {
    for (seconds, nanos) in instants(2000) {
        let (second, fraction) = (random.below(62) as u32, random.fraction());
        same!(|api| {
            let at = api::DateTime::from_timestamp(seconds, nanos).unwrap();
            let replaced = [at.with_second(second), at.with_nanosecond(fraction)];
            (at.second(), replaced.map(|at| at.map(|at| instant!(at))))
        });
    }
}

/// The instants of a reading: none, one or two. The text shows the offset.
macro_rules! resolved {
    ($krate:ident, $result:expr) => {
        match $result {
            $krate::LocalResult::Single(at) => vec![(at.timestamp(), at.to_rfc3339())],
            $krate::LocalResult::Ambiguous(first, second) => [first, second]
                .map(|at| (at.timestamp(), at.to_rfc3339()))
                .to_vec(),
            $krate::LocalResult::None => vec![],
        }
    };
}

fn calendar_readings_match(random: &mut Random) {
    let offsets = OFFSETS.map(offsets);
    let years = [
        -262_144, -262_143, -1, 0, 1900, 2024, 2026, 262_142, 262_143,
    ];
    for _ in 0..20_000 {
        let y = random.pick(&years);
        let (mo, d) = random.pick(&[(0, 1), (1, 0), (1, 1), (2, 29), (4, 31), (12, 31), (13, 1)]);
        let [h, mi, s] = [25, 61, 61].map(|end| random.below(end) as u32);
        let (our_offset, their_offset) = random.pick(&offsets);
        same!(
            |api| resolved!(api, api::Utc.with_ymd_and_hms(y, mo, d, h, mi, s)),
            "{y}-{mo}-{d} {h}:{mi}:{s}"
        );
        assert_eq!(
            resolved!(ours, our_offset.with_ymd_and_hms(y, mo, d, h, mi, s)),
            resolved!(theirs, their_offset.with_ymd_and_hms(y, mo, d, h, mi, s)),
            "{y}-{mo}-{d} {h}:{mi}:{s} {their_offset}"
        );
    }
}

/// From 1900 to 2100, in microseconds: what the clock of every system can hold.
fn system_times_match(random: &mut Random) {
    for _ in 0..2000 {
        let seconds = random.between(-2_208_988_800, 4_102_444_800);
        let nanos = random.below(1_000_000) as u32 * 1000;
        let (our, their) = both(seconds, nanos);
        let system = SystemTime::from(their);
        assert_eq!(SystemTime::from(our), system);
        assert_eq!(OurUtc::from(system), our);
    }
    let before = SystemTime::now();
    let now = SystemTime::from(ours::Utc::now());
    let tick = std::time::Duration::from_micros(1);
    assert!(before - tick <= now && now <= SystemTime::now() + tick);
}

fn limits_match() {
    let (first, last) = first_and_last();
    for seconds in [i64::MIN, first - 1, first, 0, last, last + 1, i64::MAX] {
        // A billion nanoseconds is a leap second for `chrono` when the second is 59.
        for nanos in [0, 1, 999_999_999, 2_000_000_000, u32::MAX] {
            same!(
                |api| api::DateTime::from_timestamp(seconds, nanos).map(|at| instant!(at)),
                "{seconds} {nanos}"
            );
        }
    }
    assert!(ours::DateTime::from_timestamp(0, 1_000_000_000).is_none());
    assert!(theirs::DateTime::from_timestamp(0, 1_000_000_000).is_none());
    let (first, last) = (first * 1000, last * 1000 + 999);
    for millis in [i64::MIN, first - 1, first, -1, 0, last, last + 1, i64::MAX] {
        same!(|api| api::DateTime::from_timestamp_millis(millis).map(|at| instant!(at)));
        same!(|api| resolved!(api, api::Utc.timestamp_millis_opt(millis)));
    }
    for nanos in [i64::MIN, -1, 0, 1, i64::MAX] {
        same!(|api| instant!(api::DateTime::from_timestamp_nanos(nanos)));
    }
    same!(|api| instant!(api::DateTime::UNIX_EPOCH));
    operators_match();
}

/// The operators give the checked result, or panic out of range.
fn operators_match() {
    let (first, last) = first_and_last();
    same!(|api| {
        let first = api::DateTime::from_timestamp(first, 0).unwrap();
        let last = api::DateTime::from_timestamp(last, 999_999_999).unwrap();
        let (step, day) = (api::Duration::microseconds(1), api::Duration::days(1));
        let mut next = first;
        next += step;
        assert!(catch_unwind(|| last + step).is_err());
        assert!(catch_unwind(|| first - step).is_err());
        assert!(catch_unwind(|| first.date_naive() - day).is_err());
        assert!(catch_unwind(|| last.date_naive() - -day).is_err());
        (instant!(next), instant!(last - step))
    });
    // Days backward and forward, some of them not whole.
    let hours = [-49, -25, 0, 23, 24, 9600].map(|hours| hours * 3600);
    for back in hours.into_iter().chain([-1, 1]) {
        same!(|api| {
            let at = api::DateTime::from_timestamp(1_798_296_807, 0).unwrap();
            let date = at.date_naive() - api::Duration::seconds(back);
            date.format("%Y-%m-%d").to_string()
        });
    }
}

#[test]
fn accepted_text_never_panics() {
    let mut texts = vec![];
    for date in ["9999-12-31", "9999-12-30", "0000-01-01", "0000-01-02"] {
        for time in ["00:00:00", "23:59:59", "12:00:00.123", "00:30:00.999999999"] {
            for offset in ["Z", "+01:00", "-01:00", "+23:59", "-23:59", "-00:00"] {
                texts.push(format!("{date}T{time}{offset}"));
            }
        }
    }
    for text in &texts {
        let our = ours::DateTime::parse_from_rfc3339(text).unwrap();
        let their = theirs::DateTime::parse_from_rfc3339(text).unwrap();
        assert_eq!(our_texts(our), their_texts(&their), "{text}");
        assert_eq!(
            our_texts(our.with_timezone(&ours::Utc)),
            their_texts(&their.with_timezone(&theirs::Utc)),
            "{text}"
        );
    }
    // The app rewrites this one in UTC, compares and rejects it.
    let next_year = ours::DateTime::parse_from_rfc3339("9999-12-31T23:59:59-01:00").unwrap();
    assert_eq!(
        next_year.with_timezone(&ours::Utc).to_rfc3339(),
        "+10000-01-01T00:59:59+00:00"
    );
}

#[test]
fn written_text_is_read_back() {
    let offsets = OFFSETS.map(offsets);
    let mut random = Random::new();
    let mut read = 0;
    for (seconds, nanos) in instants(20_000) {
        if !offset_fits(seconds) {
            continue;
        }
        let (our, their) = both(seconds, nanos);
        let (_, offset) = random.pick(&offsets);
        let shown = their.with_timezone(&offset);
        for (text, json) in [
            (their.to_rfc3339(), serde_json::to_string(&their).unwrap()),
            (shown.to_rfc3339(), serde_json::to_string(&shown).unwrap()),
        ] {
            // Years with a sign are written but not read, here and in `parse_from_rfc3339`.
            if text.starts_with(['+', '-']) {
                assert_eq!(reading!(theirs, &text), None, "{text}");
                assert_eq!(reading!(ours, &text), None, "{text}");
                continue;
            }
            let strict = ours::DateTime::parse_from_rfc3339(&text).unwrap();
            assert_eq!(strict, our, "{text}");
            assert_eq!(OurUtc::from(strict), our, "{text}");
            assert_eq!(text.parse::<OurUtc>(), Ok(our), "{text}");
            let from_json: OurUtc = serde_json::from_str(&json).unwrap();
            assert_eq!(from_json, our, "{json}");
            read += 1;
        }
    }
    assert!(read > 20_000, "{read} read");
}

#[test]
fn task_stamp_matches_chrono() {
    const PATTERN: &str = "%Y%m%d-%H%M%S";
    let their = |text: &str| theirs::NaiveDateTime::parse_from_str(text, PATTERN).is_ok();
    let our = |text: &str| ours::NaiveDateTime::parse_from_str(text, PATTERN).is_ok();
    let mut random = Random::new();
    let mut accepted = 0;
    for _ in 0..200_000 {
        let date = random.below(10_000) * 10_000 + random.below(14) * 100 + random.below(33);
        let time = random.below(25) * 10_000 + random.below(61) * 100 + random.below(60);
        let stamp = format!("{date:08}-{time:06}");
        assert_eq!(our(&stamp), their(&stamp), "{stamp}");
        accepted += u32::from(our(&stamp));
    }
    assert!(
        (100_000..190_000).contains(&accepted),
        "{accepted} accepted"
    );
    assert!(!our("20261226_145327") && !their("20261226_145327"));
    assert!(ours::NaiveDateTime::parse_from_str("20261226-145327", "%Y%m%d-%H%M").is_err());
}

/// Set in the process that compares one system time zone.
#[cfg(unix)]
const CHILD: &str = "WALL_CLOCK_CHILD";
#[cfg(unix)]
const SYSTEM_ZONES: [&str; 23] = [
    "UTC",
    "America/New_York",
    "America/Los_Angeles",
    "America/Argentina/Buenos_Aires",
    "Europe/Madrid",
    "Europe/London",
    "Australia/Sydney",
    "Australia/Lord_Howe",
    "America/Santiago",
    "Asia/Kolkata",
    // How the zone is chosen. One that is missing must be missing for both.
    "",
    "localtime",
    ":America/New_York",
    "/usr/share/zoneinfo/Europe/London",
    "posix/Europe/London",
    "america/new_york",
    "Foo/Bar",
    "<-03>3",
    "EST5EDT,M3.2.0,M11.1.0",
    // Southern rules, whatever the time zone files of the machine are like.
    "AEST-10AEDT,M10.1.0,M4.1.0/3",
    "<+1030>-10:30<+11>-11,M10.1.0,M4.1.0",
    // Hours only `jiff` accepts.
    "EST5EDT,M3.2.0/26,M11.1.0",
    "EST5EDT,M3.2.0/-1,M11.1.0",
];

/// Runs only this test again, in a process with that `TZ`.
#[cfg(unix)]
fn run_again(test: &str, zone: &str) -> std::process::Output {
    Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "--show-output", test])
        .env("TZ", zone)
        .env(CHILD, "1")
        .output()
        .unwrap()
}

/// Shows what every process that failed printed.
#[cfg(unix)]
fn assert_passed(runs: &[(&str, std::process::Output)]) {
    let mut failures = String::new();
    for (zone, run) in runs {
        let text = String::from_utf8_lossy(&run.stdout);
        // A name that matches no test also exits with 0.
        if !run.status.success() || !text.contains("1 passed") {
            write!(failures, "TZ={zone:?}\n{text}").unwrap();
        }
    }
    assert!(failures.is_empty(), "{failures}");
}

/// The system time zone is one for each process, so each one is compared in its own.
#[cfg(unix)]
fn in_every_system_zone(test: &str, compare: fn()) {
    if std::env::var_os(CHILD).is_some() {
        return compare();
    }
    assert_passed(&SYSTEM_ZONES.map(|zone| (zone, run_again(test, zone))));
}

/// Windows has no `TZ`: only the zone of the machine.
#[cfg(windows)]
fn in_every_system_zone(_: &str, compare: fn()) {
    compare();
}

fn both_local(seconds: i64, nanos: u32) -> (ours::DateTime<ours::Local>, TheirLocal) {
    let (our, their) = both(seconds, nanos);
    (
        our.with_timezone(&ours::Local),
        their.with_timezone(&theirs::Local),
    )
}

type TheirLocal = theirs::DateTime<theirs::Local>;

fn their_offset(seconds: i64) -> i32 {
    let at = theirs::DateTime::from_timestamp(seconds, 0).unwrap();
    at.with_timezone(&theirs::Local).offset().local_minus_utc()
}

/// The first instant after each change of offset in those years, or the first of July in a zone
/// without changes.
fn changes(years: std::ops::Range<i32>) -> Vec<i64> {
    let start_of = |year, month| {
        let at = theirs::Utc.with_ymd_and_hms(year, month, 1, 0, 0, 0);
        at.unwrap().timestamp()
    };
    let (start, end, step) = (start_of(years.start, 1), start_of(years.end, 1), 1800);
    let mut found = vec![];
    for from in (start..end).step_by(step as usize) {
        let (mut before, mut after) = (from, from + step);
        if their_offset(before) == their_offset(after) {
            continue;
        }
        while after - before > 1 {
            let middle = i64::midpoint(before, after);
            if their_offset(middle) == their_offset(before) {
                before = middle;
            } else {
                after = middle;
            }
        }
        found.push(after);
    }
    if found.is_empty() {
        found.push(start_of(years.start, 7));
    }
    found
}

#[test]
fn local_text_matches_chrono() {
    in_every_system_zone("local_text_matches_chrono", || {
        // Up to the year 9999: past it, the offset is a known difference.
        let (start, end) = (-60_000_000_000, YEAR_10000 - DAY);
        let recent = (0, 4_102_444_800);
        let mut random = Random::new();
        for case in 0..2000 {
            let (start, end) = if case % 2 == 0 { recent } else { (start, end) };
            let (our, their) = both_local(random.between(start, end), random.fraction());
            assert_eq!(our_texts(our), their_texts(&their));
            let pattern = "%Y-%m-%d";
            assert_eq!(
                our.date_naive().format(pattern).to_string(),
                their.date_naive().format(pattern).to_string()
            );
        }
        let (our, their) = (ours::Local::now(), theirs::Local::now());
        assert!(our.timestamp().abs_diff(their.timestamp()) < 60);
        assert_eq!(
            our.offset().local_minus_utc(),
            their.offset().local_minus_utc()
        );
    });
}

/// What the clock shows at a Unix time that already includes the offset.
fn clock(local: i64) -> theirs::NaiveDateTime {
    let at = theirs::DateTime::from_timestamp(local, 0).unwrap();
    at.naive_utc()
}

#[test]
fn local_readings_match_chrono() {
    in_every_system_zone("local_readings_match_chrono", || {
        for change in changes(2026..2029) {
            let local = change + i64::from(their_offset(change - 1));
            for step in (-3 * 3600..=4 * 3600).step_by(300) {
                for second in [-1, 0, 1] {
                    let reading = clock(local + step + second);
                    let our = ours::Local.with_ymd_and_hms(
                        reading.year(),
                        reading.month(),
                        reading.day(),
                        reading.hour(),
                        reading.minute(),
                        reading.second(),
                    );
                    let our = resolved!(ours, our);
                    let their = resolved!(theirs, theirs::Local.from_local_datetime(&reading));
                    assert_eq!(our, their, "{reading}");
                }
            }
        }
    });
}

/// The first ten are the ones of the record.
#[cfg(any(unix, feature = "cron"))]
const EXPRESSIONS: [&str; 14] = [
    "* * * * *",
    "*/15 * * * *",
    "0 * * * *",
    "30 * * * *",
    "30 1 * * *",
    "0 2 * * *",
    "30 2 * * *",
    "0 3 * * *",
    "0 9 * * 1-5",
    "0 */2 * * *",
    "0/15 * * * *",
    "0 0 * * *",
    "0 1 * * *",
    "15 0 * * 0",
];

/// An expression, read as the app does.
#[cfg(any(unix, feature = "cron"))]
fn cron(expression: &str) -> croner::Cron {
    let parser = croner::parser::CronParser::builder()
        .sloppy_ranges(true)
        .build();
    parser.parse(expression).unwrap()
}

#[cfg(feature = "cron")]
#[test]
fn schedules_match_chrono() {
    in_every_system_zone("schedules_match_chrono", || {
        let crons = EXPRESSIONS.map(cron);
        for change in changes(2026..2029) {
            for seconds in (change - 30 * 3600..=change + 30 * 3600).step_by(1733) {
                for nanos in [0, 123_456_789] {
                    let (our, their) = both_local(seconds, nanos);
                    for (cron, expression) in crons.iter().zip(EXPRESSIONS) {
                        assert_eq!(
                            shown!(cron.find_next_occurrence(&our, false).unwrap()),
                            shown!(cron.find_next_occurrence(&their, false).unwrap()),
                            "{expression} after {their:?}"
                        );
                        assert_eq!(
                            shown!(cron.find_previous_occurrence(&our, true).unwrap()),
                            shown!(cron.find_previous_occurrence(&their, true).unwrap()),
                            "{expression} until {their:?}"
                        );
                    }
                }
            }
        }
    });
}

/// A zone file that is gone or cut short when it is read again leaves the zone as it was.
#[cfg(unix)]
#[test]
fn a_failed_reread_matches_chrono() {
    if std::env::var_os(CHILD).is_none() {
        let folder = env!("CARGO_TARGET_TMPDIR");
        let file = format!("{folder}/reread-{}.tzif", std::process::id());
        std::fs::copy("/usr/share/zoneinfo/America/New_York", &file).unwrap();
        let run = run_again("a_failed_reread_matches_chrono", &file);
        // The child leaves half a file, or none if it failed early.
        let _ = std::fs::remove_file(&file);
        return assert_passed(&[(&file, run)]);
    }
    let file = std::env::var("TZ").unwrap();
    let compare = |file_is: &str| {
        let (our, their) = both_local(1_751_328_000, 0);
        assert_eq!(our.to_rfc3339(), their.to_rfc3339(), "{file_is}");
        assert_eq!(our.offset().local_minus_utc(), -14400, "{file_is}");
    };
    let wait_for_reread = || std::thread::sleep(std::time::Duration::from_millis(1100));
    compare("complete");
    let bytes = std::fs::read(&file).unwrap();
    std::fs::remove_file(&file).unwrap();
    wait_for_reread();
    compare("missing");
    std::fs::write(&file, &bytes[..bytes.len() / 2]).unwrap();
    wait_for_reread();
    compare("cut short");
}

/// The only accepted differences. Anything else goes back to the plan.
#[test]
fn known_differences_from_chrono() {
    // A leap second is read as the last ordinary one.
    let leap = "2026-12-26T14:53:60Z";
    let our: OurUtc = leap.parse().unwrap();
    let their: TheirUtc = leap.parse().unwrap();
    assert_eq!(our.to_rfc3339(), "2026-12-26T14:53:59+00:00");
    assert_eq!(their.to_rfc3339(), "2026-12-26T14:53:60+00:00");

    // JSON accepts only complete dates.
    for text in [
        "2026-12-6T14:53:27Z",
        "2026-12-26T14:53:27+0000",
        "2026-12-26T14:53:27 +00:00",
        "2026-12-26 14:53:27 UTC",
        "+10000-01-01T00:59:59Z",
    ] {
        let json = format!("{text:?}");
        assert!(serde_json::from_str::<OurUtc>(&json).is_err(), "{text}");
        assert!(serde_json::from_str::<TheirUtc>(&json).is_ok(), "{text}");
    }

    // A task stamp has 15 characters and no leap second.
    for stamp in ["20261226-235960", "2026122-145327"] {
        let pattern = "%Y%m%d-%H%M%S";
        assert!(ours::NaiveDateTime::parse_from_str(stamp, pattern).is_err());
        assert!(theirs::NaiveDateTime::parse_from_str(stamp, pattern).is_ok());
    }
}

const FIXTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures");

/// The record that `frozen_record.rs` reads. With `WALL_CLOCK_WRITE_RECORD=1`, writes it first.
#[test]
fn record_is_what_chrono_writes() {
    #[cfg(unix)]
    if std::env::var_os(CHILD).is_some() {
        return print_zone_rows();
    }
    check_record("text", &text_rows());
    check_record("parse", &parse_rows());
    // Windows has no `TZ` to choose the zone with.
    #[cfg(unix)]
    for (name, rows) in zone_rows("record_is_what_chrono_writes") {
        check_record(name, &rows);
    }
}

fn check_record(name: &str, rows: &[String]) {
    let path = format!("{FIXTURES}/{name}.tsv");
    let text = format!("# chrono 0.4.46\n{}\n", rows.join("\n"));
    if std::env::var("WALL_CLOCK_WRITE_RECORD").is_ok_and(|value| value == "1") {
        std::fs::write(&path, &text).unwrap();
    }
    let saved = std::fs::read_to_string(&path).unwrap();
    let mut lines = saved.lines().zip(text.lines());
    let change = lines.find(|(saved, written)| saved != written);
    assert!(saved == text, "{name}.tsv differs, first at {change:?}");
}

fn text_rows() -> Vec<String> {
    fn row<Tz: theirs::TimeZone>(at: &theirs::DateTime<Tz>, offset: i32) -> String
    where
        Tz::Offset: std::fmt::Display,
    {
        let (seconds, nanos) = (at.timestamp(), at.nanosecond());
        let texts = their_texts(at)[..18].join("\t").replace('"', "");
        format!("{seconds}\t{nanos}\t{offset}\t{texts}")
    }
    let nanos = [0, 123_000_000, 123_456_000, 123_456_789];
    let in_2026 = nanos.map(|nanos| (1_798_296_807, nanos));
    let ends = [(-1, 999_999_999), (YEAR_10000 - 1, 0)];
    let at = [&[(0, 0)], &in_2026[..], &ends, &instants(57)].concat();
    let mut rows: Vec<String> = at.iter().map(|&(s, n)| row(&both(s, n).1, 0)).collect();
    for (_, offset) in OFFSETS.map(offsets) {
        let shown = in_2026.map(|(s, n)| both(s, n).1.with_timezone(&offset));
        rows.extend(shown.map(|at| row(&at, offset.local_minus_utc())));
    }
    rows
}

fn parse_rows() -> Vec<String> {
    use theirs::SecondsFormat::{Millis, Nanos};
    const ACCEPTED: &str = "2026-12-26T14:53:27Z|2026-12-26T14:53:27.123456789+00:00|\
        2026-12-26t14:53:27z|2026-12-26 14:53:27-03:30|\
        2026-12-26T14:53:27.1234567890123+05:45|2026-12-26T14:53:27.1Z|\
        0000-01-01T00:00:00Z|0000-01-01T00:00:00+01:00|9999-12-31T23:59:59.999999999Z|\
        9999-12-31T23:59:59-01:00|2026-12-26T14:53:27\u{2212}03:00|\
        2026-12-26T14:53:27-00:00|2026-12-26T14:53:27+23:59|2024-02-29T00:00:00Z";
    // The first one is empty.
    const REJECTED: &str = "|2026-12-26|2026-12-26T14:53Z|2026-12-26T14:53:27|\
        2026-12-26T14:53:27+0000|2026-12-26T14:53:27+00|2026-12-26T14:53:27+00:60|\
        2026-12-26T14:53:27+24:00|2026-12-26T14:53:27 +00:00|2026-12-26 14:53:27 UTC|\
        2026-12-26T14:53:27.Z|2026-12-6T14:53:27Z|2025-02-29T00:00:00Z|\
        2026-13-01T00:00:00Z|2026-12-26T24:00:00Z|2026-12-26T14:60:00Z|\
        2026-12-26T14:53:61Z| 2026-12-26T14:53:27Z|2026-12-26T14:53:27Z |\
        +10000-01-01T00:00:00Z";
    const STAMPS: &str = "20261226-145327|20240229-000000|20260230-000000|20261226-240000|\
        20260229-120000|20261301-120000|20261226-146027|20261226_145327";
    let mut rows = vec![];
    for text in ACCEPTED.split('|').chain(REJECTED.split('|')) {
        let result = match theirs::DateTime::parse_from_rfc3339(text) {
            Ok(at) => {
                let exact = at.to_rfc3339_opts(Nanos, false);
                let utc = at.to_utc().to_rfc3339_opts(Millis, true);
                format!("{}\t{exact}\t{utc}", at.timestamp())
            }
            Err(_) => "E".into(),
        };
        rows.push(format!("rfc3339\t{text}\t{result}"));
    }
    for stamp in STAMPS.split('|') {
        let read = theirs::NaiveDateTime::parse_from_str(stamp, PATTERNS[0]);
        let result = if read.is_ok() { "OK" } else { "E" };
        rows.push(format!("stamp\t{stamp}\t{result}"));
    }
    rows
}

/// The rows of `readings.tsv` and `schedules.tsv`, from one process for each zone.
#[cfg(unix)]
fn zone_rows(test: &str) -> [(&'static str, Vec<String>); 2] {
    const ZONES: &str = "UTC America/New_York America/Los_Angeles \
        America/Argentina/Buenos_Aires Europe/Madrid Europe/London Asia/Kolkata \
        sydney-full sydney-compact <+1030>-10:30<+11>-11,M10.1.0,M4.1.0";
    let mut files = [("readings", vec![]), ("schedules", vec![])];
    for zone in ZONES.split(' ') {
        let file = format!("{FIXTURES}/{zone}.tzif");
        let is_file = zone.starts_with("sydney-");
        let runs = [(zone, run_again(test, if is_file { &file } else { zone }))];
        assert_passed(&runs);
        for line in String::from_utf8_lossy(&runs[0].1.stdout).lines() {
            for (name, rows) in &mut files {
                if let Some(row) = line.strip_prefix(&format!("ROW {name} ")) {
                    rows.push(format!("{zone}\t{row}"));
                }
            }
        }
    }
    files
}

/// Prints the rows of the system time zone, around its changes of 2025.
#[cfg(unix)]
fn print_zone_rows() {
    for change in changes(2025..2026) {
        let before = their_offset(change - 1);
        // A zone without changes has no readings in the record.
        if before != their_offset(change) {
            let steps = [
                -5400, -3601, -3600, -3599, -1, 0, 1, 1799, 3599, 3600, 3601, 5400,
            ];
            for step in steps {
                let reading = clock(change + i64::from(before) + step);
                let found = resolved!(theirs, theirs::Local.from_local_datetime(&reading));
                let result = match &found[..] {
                    [] => "N".into(),
                    [(at, _)] => format!("S:{at}"),
                    [(first, _), (second, _), ..] => format!("A:{first},{second}"),
                };
                let reading = reading.format("%Y-%m-%dT%H:%M:%S");
                println!("ROW readings {reading}\t{result}");
            }
        }
        for from in [-5400, -1800, -1, 0, 1800, 5400].map(|step| change + step) {
            let (_, at) = both_local(from, 0);
            for expression in &EXPRESSIONS[..10] {
                let cron = cron(expression);
                let next = cron.find_next_occurrence(&at, false).unwrap();
                let last = cron.find_previous_occurrence(&at, true).unwrap();
                let (next, last) = (next.timestamp(), last.timestamp());
                println!("ROW schedules {expression}\t{from}\t{next}\t{last}");
            }
        }
    }
}
