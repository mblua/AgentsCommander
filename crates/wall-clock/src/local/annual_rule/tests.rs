use super::*;
use LocalResult::{Ambiguous, None as Skipped, Single};

/// Month, day, hour, minute and second of a reading in 2025.
type Reading = [u32; 5];

fn reading([month, day, hour, minute, second]: Reading) -> Civil {
    Civil::new(2025, month, day, hour, minute, second).unwrap()
}

/// Both changes happen at the same milliseconds past their readings.
fn rule(
    [standard, daylight]: [i32; 2],
    [to_standard, to_daylight]: [Reading; 2],
    millis: u32,
) -> AnnualRule {
    let change = |at, before, after| Change {
        at: reading(at),
        millis,
        before,
        after,
    };
    let changes = [
        Some(change(to_standard, daylight, standard)),
        Some(change(to_daylight, standard, daylight)),
    ];
    AnnualRule::new(standard, changes)
}

fn pacific() -> AnnualRule {
    rule([-28800, -25200], [[11, 2, 2, 0, 0], [3, 9, 2, 0, 0]], 0)
}

fn chile() -> AnnualRule {
    let changes = [[4, 5, 23, 59, 59], [9, 6, 23, 59, 59]];
    rule([-14400, -10800], changes, 999)
}

#[test]
fn weekdays_of_a_month() {
    let cases = [
        ((3, 0, 2), Some(9)),
        ((11, 0, 1), Some(2)),
        ((4, 6, 1), Some(5)),
        ((9, 6, 1), Some(6)),
        ((3, 0, 5), Some(30)),
        ((2, 6, 5), Some(22)),
        ((13, 0, 1), None),
        ((3, 7, 1), None),
        ((3, 0, 0), None),
        ((3, 0, 6), None),
    ];
    for ((month, weekday, nth), expected) in cases {
        let found = nth_weekday(2025, month, weekday, nth);
        assert_eq!(found, expected, "{month} {weekday} {nth}");
    }
}

#[test]
fn instants_at_the_edges() {
    let cases = [
        (pacific(), 1_741_514_399, 999_999_999, -28800),
        (pacific(), 1_741_514_400, 0, -25200),
        (pacific(), 1_762_073_999, 999_999_999, -25200),
        (pacific(), 1_762_074_000, 0, -28800),
        (chile(), 1_743_908_399, 998_999_999, -10800),
        (chile(), 1_743_908_399, 999_000_000, -14400),
        (chile(), 1_757_217_599, 998_999_999, -14400),
        (chile(), 1_757_217_599, 999_000_000, -10800),
    ];
    for (rule, seconds, nanos, expected) in cases {
        let found = rule.offset_at(seconds, nanos);
        assert_eq!(found, expected, "{seconds} {nanos}");
    }
}

#[test]
fn readings_at_the_edges() {
    let cases = [
        (pacific(), [3, 9, 1, 59, 59], Single(-28800)),
        (pacific(), [3, 9, 2, 0, 0], Single(-28800)),
        (pacific(), [3, 9, 2, 0, 1], Skipped),
        (pacific(), [3, 9, 2, 59, 59], Skipped),
        (pacific(), [3, 9, 3, 0, 0], Single(-25200)),
        (pacific(), [11, 2, 0, 59, 59], Single(-25200)),
        (pacific(), [11, 2, 1, 0, 0], Ambiguous(-25200, -28800)),
        (pacific(), [11, 2, 1, 59, 59], Ambiguous(-25200, -28800)),
        (pacific(), [11, 2, 2, 0, 0], Ambiguous(-25200, -28800)),
        (pacific(), [11, 2, 2, 0, 1], Single(-28800)),
        (chile(), [1, 1, 0, 0, 0], Single(-10800)),
        (chile(), [4, 5, 22, 59, 59], Single(-10800)),
        (chile(), [4, 5, 23, 0, 0], Ambiguous(-10800, -14400)),
        (chile(), [4, 5, 23, 59, 59], Ambiguous(-10800, -14400)),
        (chile(), [4, 6, 0, 0, 0], Single(-14400)),
        (chile(), [9, 6, 23, 59, 58], Single(-14400)),
        (chile(), [9, 6, 23, 59, 59], Single(-14400)),
        (chile(), [9, 7, 0, 0, 0], Skipped),
        (chile(), [9, 7, 0, 59, 59], Skipped),
        (chile(), [9, 7, 1, 0, 0], Single(-10800)),
        (chile(), [12, 31, 23, 59, 59], Single(-10800)),
    ];
    for (rule, at, expected) in cases {
        assert_eq!(rule.offsets_for(reading(at)), expected, "{at:?}");
    }
}

#[cfg(feature = "cron")]
#[derive(Clone, Copy, Debug)]
struct Annual(AnnualRule);

#[cfg(feature = "cron")]
impl crate::zone::Zone for Annual {
    fn offset_at(&self, unix_seconds: i64, nanos: u32) -> i32 {
        self.0.offset_at(unix_seconds, nanos)
    }

    fn offsets_for(&self, civil: Civil) -> LocalResult<i32> {
        self.0.offsets_for(civil)
    }
}

/// Each case is an expression and its next five runs after `start`, in UTC.
#[cfg(feature = "cron")]
fn runs_are(rule: AnnualRule, start: &str, cases: &[&str]) {
    use crate::datetime::DateTime;
    use crate::zone::Utc;
    let start: DateTime<Utc> = start.parse().unwrap();
    for case in cases {
        let (expression, expected) = case.split_once(": ").unwrap();
        let parser = croner::parser::CronParser::builder()
            .sloppy_ranges(true)
            .build();
        let cron = parser.parse(expression).unwrap();
        let mut at = start.with_timezone(&Annual(rule));
        let found = [(); 5].map(|()| {
            at = cron.find_next_occurrence(&at, false).unwrap();
            let run = at.with_timezone(&Utc);
            run.format("%m-%d %H:%M:%S").to_string()
        });
        let expected: Vec<String> = expected.split(", ").map(|at| format!("{at}:00")).collect();
        assert_eq!(found[..], expected[..], "{expression} from {start}");
    }
}

/// The 10:00 that comes twice in the Pacific spring is what the app does today.
#[cfg(feature = "cron")]
#[test]
fn schedules_on_change_days() {
    const PACIFIC_AUTUMN: [&str; 5] = [
        "0 1 * * *: 11-02 08:00, 11-03 09:00, 11-04 09:00, 11-05 09:00, 11-06 09:00",
        "30 1 * * *: 11-02 08:30, 11-03 09:30, 11-04 09:30, 11-05 09:30, 11-06 09:30",
        "0 2 * * *: 11-02 09:00, 11-03 10:00, 11-04 10:00, 11-05 10:00, 11-06 10:00",
        "0 */2 * * *: 11-02 09:00, 11-02 10:00, 11-02 12:00, 11-02 14:00, 11-02 16:00",
        "*/30 * * * *: 11-02 07:30, 11-02 08:00, 11-02 08:30, 11-02 09:00, 11-02 09:30",
    ];
    const PACIFIC_SPRING: [&str; 4] = [
        "30 1 * * *: 03-09 09:30, 03-10 08:30, 03-11 08:30, 03-12 08:30, 03-13 08:30",
        "30 2 * * *: 03-09 10:00, 03-10 09:30, 03-11 09:30, 03-12 09:30, 03-13 09:30",
        "0 */2 * * *: 03-09 10:00, 03-09 11:00, 03-09 13:00, 03-09 15:00, 03-09 17:00",
        "*/30 * * * *: 03-09 08:30, 03-09 09:00, 03-09 09:30, 03-09 10:00, 03-09 10:00",
    ];
    const SYDNEY_AUTUMN: [&str; 2] = [
        "30 2 * * *: 04-05 15:30, 04-06 16:30, 04-07 16:30, 04-08 16:30, 04-09 16:30",
        "0 */2 * * *: 04-05 16:00, 04-05 18:00, 04-05 20:00, 04-05 22:00, 04-06 00:00",
    ];
    const SYDNEY_SPRING: [&str; 2] = [
        "30 2 * * *: 10-04 16:00, 10-05 15:30, 10-06 15:30, 10-07 15:30, 10-08 15:30",
        "0 */2 * * *: 10-04 16:00, 10-04 17:00, 10-04 19:00, 10-04 21:00, 10-04 23:00",
    ];
    const CHILE_AUTUMN: [&str; 2] = [
        "30 23 * * *: 04-06 02:30, 04-07 03:30, 04-08 03:30, 04-09 03:30, 04-10 03:30",
        "0 */2 * * *: 04-06 01:00, 04-06 04:00, 04-06 06:00, 04-06 08:00, 04-06 10:00",
    ];
    const CHILE_SPRING: [&str; 3] = [
        "0 0 * * *: 09-07 04:00, 09-08 03:00, 09-09 03:00, 09-10 03:00, 09-11 03:00",
        "30 0 * * *: 09-07 04:00, 09-08 03:30, 09-09 03:30, 09-10 03:30, 09-11 03:30",
        "0 */2 * * *: 09-07 02:00, 09-07 05:00, 09-07 07:00, 09-07 09:00, 09-07 11:00",
    ];
    let sydney = rule([36000, 39600], [[4, 6, 3, 0, 0], [10, 5, 2, 0, 0]], 0);
    runs_are(pacific(), "2025-11-02T07:00:00Z", &PACIFIC_AUTUMN);
    runs_are(pacific(), "2025-03-09T08:00:00Z", &PACIFIC_SPRING);
    runs_are(sydney, "2025-04-05T15:00:00Z", &SYDNEY_AUTUMN);
    runs_are(sydney, "2025-10-04T14:30:00Z", &SYDNEY_SPRING);
    runs_are(chile(), "2025-04-06T00:00:00Z", &CHILE_AUTUMN);
    runs_are(chile(), "2025-09-07T00:00:00Z", &CHILE_SPRING);
}
