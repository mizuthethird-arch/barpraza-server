//! The clock and the time of Madrid.

use std::time::Duration;

use kernel::Clock;
use kernel::clock::FixedClock;
use kernel::time::madrid_offset;
use time::format_description::well_known::Rfc3339;
use time::{OffsetDateTime, UtcOffset};

fn at(text: &str) -> OffsetDateTime {
    OffsetDateTime::parse(text, &Rfc3339).expect("the time is RFC 3339")
}

/// Checks the offset in hours of every row, and names all rows that are wrong.
fn check_offsets(rows: &[(&str, i8)]) {
    let mut faults = Vec::new();
    for (instant, hours) in rows {
        let offset = madrid_offset(at(instant));
        if offset.as_hms() != (*hours, 0, 0) {
            faults.push(format!("{instant}: {offset}, not +{hours}"));
        }
    }
    assert!(faults.is_empty(), "{faults:#?}");
}

#[test]
fn summer_time_lasts_from_the_last_sunday_of_march_to_the_last_sunday_of_october() {
    check_offsets(&[
        ("2026-01-01T00:00:00Z", 1),
        // a Sunday of March, but not the last one
        ("2026-03-22T01:00:00Z", 1),
        ("2026-03-29T00:59:59Z", 1),
        ("2026-03-29T00:59:59.999999999Z", 1),
        ("2026-03-29T01:00:00Z", 2),
        ("2026-07-01T12:00:00Z", 2),
        // a Sunday of October, but not the last one
        ("2026-10-18T01:00:00Z", 2),
        ("2026-10-25T00:59:59Z", 2),
        ("2026-10-25T01:00:00Z", 1),
        ("2026-12-31T23:59:59Z", 1),
        // the earliest day that the last Sunday can have in March, the 25th
        ("2029-03-25T00:59:59Z", 1),
        ("2029-03-25T01:00:00Z", 2),
        // the latest one, the 31st, in both months
        ("2024-03-31T00:59:59Z", 1),
        ("2024-03-31T01:00:00Z", 2),
        ("2027-10-31T00:59:59Z", 2),
        ("2027-10-31T01:00:00Z", 1),
    ]);
}

#[test]
fn the_offset_belongs_to_the_instant_and_not_to_the_way_it_is_written() {
    check_offsets(&[
        // one second before the change in March, and the change
        ("2026-03-29T01:59:59+01:00", 1),
        ("2026-03-29T03:00:00+02:00", 2),
        ("2026-03-28T13:00:00-12:00", 2),
        // one second before the change in October, and the change
        ("2026-10-25T14:59:59+14:00", 2),
        ("2026-10-24T13:00:00-12:00", 1),
    ]);
}

#[test]
fn a_copy_of_a_fixed_clock_shares_its_time() {
    let first = FixedClock::new(at("2026-11-20T23:00:00+01:00"));
    let copy = first.clone();
    let clock = Clock::Fixed(first.clone());
    let clocks = [clock.clone(), clock, Clock::Fixed(copy.clone())];
    let times = || {
        clocks
            .each_ref()
            .map(|clock| (clock.now(), clock.now().offset()))
    };
    let all = |text: &str| [(at(text), UtcOffset::UTC); 3];

    assert_eq!(times(), all("2026-11-20T22:00:00Z"), "new");
    first.set(at("2026-11-21T05:00:00+01:00"));
    assert_eq!(times(), all("2026-11-21T04:00:00Z"), "set");
    first.advance(Duration::from_millis(1500));
    assert_eq!(times(), all("2026-11-21T04:00:01.5Z"), "advance");
    copy.advance(Duration::from_millis(500));
    assert_eq!(times(), all("2026-11-21T04:00:02Z"), "advance of the copy");
    copy.set(at("2026-11-20T22:00:00Z"));
    assert_eq!(times(), all("2026-11-20T22:00:00Z"), "set back");
}

#[test]
fn the_system_clock_tells_the_real_time_in_utc() {
    let before = OffsetDateTime::now_utc();
    let now = Clock::System.now();
    let after = OffsetDateTime::now_utc();

    assert!(before <= now && now <= after, "{now} is not the real time");
    assert_eq!(now.offset(), UtcOffset::UTC);
}
