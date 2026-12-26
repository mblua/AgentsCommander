//! Compares this crate with the real `chrono`, result by result.
use real_chrono as theirs;
use real_chrono::{Datelike as _, TimeZone as _, Timelike as _};
use std::fmt::Write as _;
use std::panic::catch_unwind;
#[cfg(unix)]
use std::process::Command;
use std::time::SystemTime;
use wall_clock as ours;
use wall_clock::{TimeZone as _, Timelike as _};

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
    "-03:00", "+05:45", "-03:30", "-00:01", "+01:00", "+23:59", "-23:59",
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

fn our_texts<Tz: ours::Zone>(at: ours::DateTime<Tz>) -> Vec<String> {
    use ours::SecondsFormat::{AutoSi, Micros, Millis, Nanos, Secs};
    let mut texts = vec![
        at.to_rfc3339(),
        serde_json::to_string(&at).unwrap(),
        format!("{at}"),
        format!("{at:?}"),
        format!("{at:>60}|{at:<60?}|"),
        format!("{:>40}|{:04}|", at.format("%Y%m%d-%H%M%S"), at.format("%m")),
        format!("{:*^30.12}", at.format("%Y-%m-%d %H:%M:%S%.3f")),
    ];
    for precision in [Secs, Millis, Micros, Nanos, AutoSi] {
        texts.push(at.to_rfc3339_opts(precision, true));
        texts.push(at.to_rfc3339_opts(precision, false));
    }
    texts.extend(PATTERNS.map(|pattern| at.format(pattern).to_string()));
    texts
}

fn their_texts<Tz: theirs::TimeZone>(at: &theirs::DateTime<Tz>) -> Vec<String>
where
    Tz::Offset: std::fmt::Display,
{
    use theirs::SecondsFormat::{AutoSi, Micros, Millis, Nanos, Secs};
    let mut texts = vec![
        at.to_rfc3339(),
        serde_json::to_string(at).unwrap(),
        format!("{at}"),
        format!("{at:?}"),
        format!("{at:>60}|{at:<60?}|"),
        format!("{:>40}|{:04}|", at.format("%Y%m%d-%H%M%S"), at.format("%m")),
        format!("{:*^30.12}", at.format("%Y-%m-%d %H:%M:%S%.3f")),
    ];
    for precision in [Secs, Millis, Micros, Nanos, AutoSi] {
        texts.push(at.to_rfc3339_opts(precision, true));
        texts.push(at.to_rfc3339_opts(precision, false));
    }
    texts.extend(PATTERNS.map(|pattern| at.format(pattern).to_string()));
    texts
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
        let (our, their) = (our.date_naive(), their.date_naive());
        for pattern in ["%Y/%m/%d", "%Y", "%H", "%.3f", "%:z"] {
            let (mut our_text, mut their_text) = (String::new(), String::new());
            let our_result = write!(our_text, "{}", our.format(pattern));
            let their_result = write!(their_text, "{}", their.format(pattern));
            assert_eq!(
                our_result.map(|()| our_text),
                their_result.map(|()| their_text)
            );
        }
    }
    let (our, _) = both(0, 0);
    for pattern in ["%y", "%.6f", "%z", "%%", "%", "%.3", "%:", "%\u{e9}"] {
        assert!(write!(String::new(), "{}", our.format(pattern)).is_err());
    }
}

/// Instant, nanoseconds and offset of a text, or `None` if it is rejected.
fn our_reading(text: &str) -> Option<(i64, u32, i32)> {
    let at = ours::DateTime::parse_from_rfc3339(text).ok()?;
    Some((
        at.timestamp(),
        at.nanosecond(),
        at.offset().local_minus_utc(),
    ))
}

fn their_reading(text: &str) -> Option<(i64, u32, i32)> {
    let at = theirs::DateTime::parse_from_rfc3339(text).ok()?;
    Some((
        at.timestamp(),
        // `chrono` keeps a leap second as nanoseconds past the ordinary one.
        at.nanosecond() % 1_000_000_000,
        at.offset().local_minus_utc(),
    ))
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
        let their = their_reading(&text);
        assert_eq!(our_reading(&text), their, "{text:?}");
        accepted += u32::from(their.is_some());
    }
    assert!((3000..50_000).contains(&accepted), "{accepted} accepted");
}

/// Everything a duration says of itself.
type DurationFacts = (i64, i64, Option<std::time::Duration>);

fn our_facts(span: ours::Duration) -> DurationFacts {
    (
        span.num_seconds(),
        span.num_milliseconds(),
        span.to_std().ok(),
    )
}

fn their_facts(span: theirs::Duration) -> DurationFacts {
    (
        span.num_seconds(),
        span.num_milliseconds(),
        span.to_std().ok(),
    )
}

fn our_instant(at: OurUtc) -> (i64, i64, Option<i64>, u32) {
    (
        at.timestamp(),
        at.timestamp_millis(),
        at.timestamp_nanos_opt(),
        at.nanosecond(),
    )
}

fn their_instant(at: TheirUtc) -> (i64, i64, Option<i64>, u32) {
    (
        at.timestamp(),
        at.timestamp_millis(),
        at.timestamp_nanos_opt(),
        at.nanosecond(),
    )
}

/// Spans of every size, both signs: from microseconds to longer than the whole range.
fn spans(random: &mut Random) -> (ours::Duration, theirs::Duration) {
    let shift = random.below(64);
    let count = random.next().cast_signed() >> shift;
    match random.below(3) {
        0 => (
            ours::Duration::microseconds(count),
            theirs::Duration::microseconds(count),
        ),
        1 => (
            ours::Duration::milliseconds(count.max(-i64::MAX)),
            theirs::Duration::milliseconds(count.max(-i64::MAX)),
        ),
        _ => (
            ours::Duration::seconds(count / 1000),
            theirs::Duration::seconds(count / 1000),
        ),
    }
}

#[test]
fn arithmetic_matches_chrono() {
    let mut random = Random::new();
    let instants = instants(20_000);
    for &(seconds, nanos) in &instants {
        let (our, their) = both(seconds, nanos);
        assert_eq!(our_instant(our), their_instant(their));

        let (our_span, their_span) = spans(&mut random);
        assert_eq!(our_facts(our_span), their_facts(their_span));
        assert_eq!(our_facts(-our_span), their_facts(-their_span));
        assert_eq!(
            our.checked_add_signed(our_span).map(our_instant),
            their.checked_add_signed(their_span).map(their_instant),
            "{their:?} + {their_span:?}"
        );
        assert_eq!(
            our.checked_sub_signed(our_span).map(our_instant),
            their.checked_sub_signed(their_span).map(their_instant),
            "{their:?} - {their_span:?}"
        );

        let (seconds, nanos) = random.pick(&instants);
        let (our_other, their_other) = both(seconds, nanos);
        assert_eq!(our_facts(our - our_other), their_facts(their - their_other));
        assert_eq!(our.cmp(&our_other), their.cmp(&their_other));
        assert_eq!(our == our_other, their == their_other);
    }
    constructors_match(&mut random);
    replaced_fields_match(&mut random);
    calendar_readings_match(&mut random);
    system_times_match(&mut random);
    limits_match();
}

fn constructors_match(random: &mut Random) {
    type Pair = (fn(i64) -> ours::Duration, fn(i64) -> theirs::Duration);
    let pairs: [Pair; 6] = [
        (ours::Duration::days, theirs::Duration::days),
        (ours::Duration::hours, theirs::Duration::hours),
        (ours::Duration::minutes, theirs::Duration::minutes),
        (ours::TimeDelta::seconds, theirs::TimeDelta::seconds),
        (ours::Duration::milliseconds, theirs::Duration::milliseconds),
        (ours::Duration::microseconds, theirs::Duration::microseconds),
    ];
    for (our, their) in pairs {
        for _ in 0..200 {
            let count = random.between(-1_000_000, 1_000_000);
            assert_eq!(our_facts(our(count)), their_facts(their(count)));
        }
        for count in [i64::MIN, -i64::MAX, i64::MAX] {
            let ours = catch_unwind(|| our_facts(our(count))).ok();
            let theirs = catch_unwind(|| their_facts(their(count))).ok();
            assert_eq!(ours, theirs, "{count}");
        }
    }
    assert_eq!(
        our_facts(ours::Duration::default()),
        their_facts(theirs::Duration::default())
    );
    let longest = std::time::Duration::from_millis(i64::MAX as u64);
    let nano = std::time::Duration::from_nanos(1);
    for span in [nano, longest, longest + nano, std::time::Duration::MAX] {
        assert_eq!(
            ours::Duration::from_std(span).ok().map(our_facts),
            theirs::Duration::from_std(span).ok().map(their_facts)
        );
    }
}

fn replaced_fields_match(random: &mut Random) {
    for (seconds, nanos) in instants(2000) {
        let (our, their) = both(seconds, nanos);
        assert_eq!(our.second(), their.second());
        let second = random.below(62) as u32;
        assert_eq!(
            our.with_second(second).map(our_instant),
            their.with_second(second).map(their_instant)
        );
        let nanos = random.fraction();
        assert_eq!(
            our.with_nanosecond(nanos).map(our_instant),
            their.with_nanosecond(nanos).map(their_instant)
        );
    }
}

/// The instant and the offset, if there is exactly one.
fn our_single<Tz: ours::Zone>(at: ours::LocalResult<ours::DateTime<Tz>>) -> Option<(i64, i32)> {
    match at {
        ours::LocalResult::Single(at) => Some((at.timestamp(), at.offset().local_minus_utc())),
        ours::LocalResult::Ambiguous(..) | ours::LocalResult::None => None,
    }
}

fn their_single<Tz: theirs::TimeZone>(
    at: theirs::LocalResult<theirs::DateTime<Tz>>,
) -> Option<(i64, i32)> {
    use theirs::Offset as _;
    let at = at.single()?;
    Some((at.timestamp(), at.offset().fix().local_minus_utc()))
}

fn calendar_readings_match(random: &mut Random) {
    let offsets = OFFSETS.map(offsets);
    let years = [
        -262_144, -262_143, -1, 0, 1900, 2024, 2026, 262_142, 262_143,
    ];
    for _ in 0..20_000 {
        let year = random.pick(&years);
        let (month, day) =
            random.pick(&[(0, 1), (1, 0), (1, 1), (2, 29), (4, 31), (12, 31), (13, 1)]);
        let hour = random.below(25) as u32;
        let (minute, second) = (random.below(61) as u32, random.below(61) as u32);
        let (our_offset, their_offset) = random.pick(&offsets);
        let label = format!("{year}-{month}-{day} {hour}:{minute}:{second} {their_offset}");
        assert_eq!(
            our_single(ours::Utc.with_ymd_and_hms(year, month, day, hour, minute, second)),
            their_single(theirs::Utc.with_ymd_and_hms(year, month, day, hour, minute, second)),
            "{label}"
        );
        assert_eq!(
            our_single(our_offset.with_ymd_and_hms(year, month, day, hour, minute, second)),
            their_single(their_offset.with_ymd_and_hms(year, month, day, hour, minute, second)),
            "{label}"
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
            assert_eq!(
                ours::DateTime::from_timestamp(seconds, nanos).map(our_instant),
                theirs::DateTime::from_timestamp(seconds, nanos).map(their_instant),
                "{seconds} {nanos}"
            );
        }
    }
    assert!(ours::DateTime::from_timestamp(0, 1_000_000_000).is_none());
    assert!(theirs::DateTime::from_timestamp(0, 1_000_000_000).is_none());
    let (first, last) = (first * 1000, last * 1000 + 999);
    for millis in [i64::MIN, first - 1, first, -1, 0, last, last + 1, i64::MAX] {
        let their = theirs::DateTime::from_timestamp_millis(millis);
        assert_eq!(
            ours::DateTime::from_timestamp_millis(millis).map(our_instant),
            their.map(their_instant)
        );
        assert_eq!(
            our_single(ours::Utc.timestamp_millis_opt(millis)),
            their_single(theirs::Utc.timestamp_millis_opt(millis))
        );
    }
    for nanos in [i64::MIN, -1, 0, 1, i64::MAX] {
        assert_eq!(
            our_instant(ours::DateTime::from_timestamp_nanos(nanos)),
            their_instant(theirs::DateTime::from_timestamp_nanos(nanos))
        );
    }
    assert_eq!(
        our_instant(ours::DateTime::UNIX_EPOCH),
        their_instant(TheirUtc::UNIX_EPOCH)
    );
    operators_match();
}

/// The operators give the checked result, or panic out of range.
fn operators_match() {
    let (first, last) = first_and_last();
    let (our_first, their_first) = both(first, 0);
    let (our_last, their_last) = both(last, 999_999_999);
    let (our_step, their_step) = (
        ours::Duration::microseconds(1),
        theirs::Duration::microseconds(1),
    );
    let mut our_next = our_first;
    our_next += our_step;
    assert_eq!(
        our_instant(our_next),
        their_instant(their_first + their_step)
    );
    assert_eq!(
        our_instant(our_last - our_step),
        their_instant(their_last - their_step)
    );
    assert!(catch_unwind(|| our_last + our_step).is_err());
    assert!(catch_unwind(|| their_last + their_step).is_err());
    assert!(catch_unwind(|| our_first - our_step).is_err());
    assert!(catch_unwind(|| their_first - their_step).is_err());

    let hour = 3600;
    for back in [
        -49 * hour,
        -25 * hour,
        -1,
        0,
        1,
        23 * hour,
        24 * hour,
        400 * DAY,
    ] {
        let (our, their) = both(1_798_296_807, 0);
        let our = our.date_naive() - ours::Duration::seconds(back);
        let their = their.date_naive() - theirs::Duration::seconds(back);
        assert_eq!(
            our.format("%Y-%m-%d").to_string(),
            their.format("%Y-%m-%d").to_string()
        );
    }
    let (our_day, their_day) = (ours::Duration::days(1), theirs::Duration::days(1));
    assert!(catch_unwind(|| our_first.date_naive() - our_day).is_err());
    assert!(catch_unwind(|| their_first.date_naive() - their_day).is_err());
    assert!(catch_unwind(|| our_last.date_naive() - -our_day).is_err());
    assert!(catch_unwind(|| their_last.date_naive() - -their_day).is_err());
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
                assert_eq!(their_reading(&text), None, "{text}");
                assert_eq!(our_reading(&text), None, "{text}");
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
        .args(["--exact", test])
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

/// The first instant after each change of offset from 2026 to 2028, or one instant of 2026 in a
/// zone without changes.
fn changes() -> Vec<i64> {
    let start_of = |year| {
        let at = theirs::Utc.with_ymd_and_hms(year, 1, 1, 0, 0, 0);
        at.unwrap().timestamp()
    };
    let (start, end, step) = (start_of(2026), start_of(2029), 1800);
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
        found.push(1_782_864_000);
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

/// Seconds, nanoseconds and offset.
type Instant = (i64, u32, i32);

fn our_local(at: ours::DateTime<ours::Local>) -> Instant {
    let offset = at.offset().local_minus_utc();
    (at.timestamp(), at.nanosecond(), offset)
}

fn their_local(at: TheirLocal) -> Instant {
    let offset = at.offset().local_minus_utc();
    (at.timestamp(), at.nanosecond(), offset)
}

#[test]
fn local_readings_match_chrono() {
    in_every_system_zone("local_readings_match_chrono", || {
        for change in changes() {
            let local = change + i64::from(their_offset(change - 1));
            for step in (-3 * 3600..=4 * 3600).step_by(300) {
                for second in [-1, 0, 1] {
                    let reading = theirs::DateTime::from_timestamp(local + step + second, 0);
                    let reading = reading.unwrap().naive_utc();
                    let our = match ours::Local.with_ymd_and_hms(
                        reading.year(),
                        reading.month(),
                        reading.day(),
                        reading.hour(),
                        reading.minute(),
                        reading.second(),
                    ) {
                        ours::LocalResult::Single(at) => vec![our_local(at)],
                        ours::LocalResult::Ambiguous(first, second) => {
                            vec![our_local(first), our_local(second)]
                        }
                        ours::LocalResult::None => vec![],
                    };
                    let their = match theirs::Local.from_local_datetime(&reading) {
                        theirs::LocalResult::Single(at) => vec![their_local(at)],
                        theirs::LocalResult::Ambiguous(first, second) => {
                            vec![their_local(first), their_local(second)]
                        }
                        theirs::LocalResult::None => vec![],
                    };
                    assert_eq!(our, their, "{reading}");
                }
            }
        }
    });
}

#[cfg(feature = "cron")]
#[test]
fn schedules_match_chrono() {
    const EXPRESSIONS: [&str; 14] = [
        "* * * * *",
        "*/15 * * * *",
        "0/15 * * * *",
        "0 * * * *",
        "30 * * * *",
        "0 0 * * *",
        "0 1 * * *",
        "30 1 * * *",
        "0 2 * * *",
        "30 2 * * *",
        "0 3 * * *",
        "0 9 * * 1-5",
        "0 */2 * * *",
        "15 0 * * 0",
    ];
    in_every_system_zone("schedules_match_chrono", || {
        let parser = croner::parser::CronParser::builder()
            .sloppy_ranges(true)
            .build();
        let crons = EXPRESSIONS.map(|expression| parser.parse(expression).unwrap());
        for change in changes() {
            for seconds in (change - 30 * 3600..=change + 30 * 3600).step_by(1733) {
                for nanos in [0, 123_456_789] {
                    let (our, their) = both_local(seconds, nanos);
                    for (cron, expression) in crons.iter().zip(EXPRESSIONS) {
                        assert_eq!(
                            our_local(cron.find_next_occurrence(&our, false).unwrap()),
                            their_local(cron.find_next_occurrence(&their, false).unwrap()),
                            "{expression} after {their:?}"
                        );
                        assert_eq!(
                            our_local(cron.find_previous_occurrence(&our, true).unwrap()),
                            their_local(cron.find_previous_occurrence(&their, true).unwrap()),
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
