//! Jobs at a time of Madrid. The clock of the job is set by the test, and the one of tokio is
//! paused: `look_at` sets the first one and lets each job look at it.

#[allow(dead_code)] // Each test program uses only a part of these.
mod http_tools;
#[allow(dead_code)]
mod jobs_tools;

use std::time::Duration;

use http_tools::run_within;
use jobs_tools::{ERROR, SECRET, Stage, a_look, at, broken, failures, has_secret};
use kernel::AppError;
use kernel::error::ErrorCode;
use kernel::jobs::at_madrid_time;
use serde_json::{Value, json};
use tokio::time::sleep;

/// Runs a test with a paused clock and gives its log.
fn run(test: impl Future<Output = ()>) -> Vec<Value> {
    run_within(Duration::from_secs(3600), "info", async {
        tokio::time::pause();
        test.await;
    })
}

/// A job at `time` of Madrid, such as "03:00", on a server that starts at `start`. The clock goes
/// through `looks`, and the job must run exactly at those that are marked with `RUNS`.
struct Row {
    what: &'static str,
    time: &'static str,
    start: &'static str,
    looks: &'static [(&'static str, bool)],
}

const RUNS: bool = true;
const WAITS: bool = false;

/// Checks every row with a job of its own, and names all rows that are wrong.
fn check(rows: &[Row]) {
    let mut faults = Vec::new();
    for row in rows {
        run(async {
            let stage = Stage::new(row.start);
            let (hour, minute) = row.time.split_once(':').expect("the time has a colon");
            let hour = hour.parse().expect("the hour is a number");
            let minute = minute.parse().expect("the minute is a number");
            let in_job = stage.clone();
            let _job = at_madrid_time(hour, minute, "close", move || {
                in_job.note("close");
                async { Ok(()) }
            })
            .start(stage.clock());
            a_look().await;
            for (time, _) in row.looks {
                stage.look_at(time).await;
            }
            let runs: Vec<_> = stage.runs().into_iter().map(|(_, time)| time).collect();
            let marked = row.looks.iter().filter(|(_, runs)| *runs);
            let expected: Vec<_> = marked.map(|(time, _)| at(time)).collect();
            if runs != expected {
                faults.push(format!("{}, {}: {runs:?}", row.what, row.time));
            }
        });
    }
    assert!(faults.is_empty(), "{faults:#?}");
}

#[test]
fn a_normal_night() {
    check(&[
        Row {
            what: "three in winter",
            time: "03:00",
            start: "2026-11-19T20:00:00Z",
            looks: &[
                ("2026-11-20T01:59:59Z", WAITS),
                ("2026-11-20T02:00:00Z", RUNS),
                ("2026-11-20T02:00:01Z", WAITS),
                ("2026-11-21T01:59:59Z", WAITS),
                ("2026-11-21T02:00:00Z", RUNS),
            ],
        },
        Row {
            what: "six in winter",
            time: "06:00",
            start: "2026-11-19T20:00:00Z",
            looks: &[
                ("2026-11-20T04:59:59Z", WAITS),
                ("2026-11-20T05:00:00Z", RUNS),
                ("2026-11-20T22:59:59Z", WAITS),
            ],
        },
        // In Madrid it is the next day before it is in UTC.
        Row {
            what: "half past midnight in summer",
            time: "00:30",
            start: "2026-07-01T12:00:00Z",
            looks: &[
                ("2026-07-01T22:29:59Z", WAITS),
                ("2026-07-01T22:30:00Z", RUNS),
                ("2026-07-02T00:30:00Z", WAITS),
                ("2026-07-02T22:30:00Z", RUNS),
            ],
        },
    ]);
}

#[test]
fn the_night_with_twenty_three_hours() {
    check(&[
        Row {
            what: "three",
            time: "03:00",
            start: "2026-03-27T20:00:00Z",
            looks: &[
                ("2026-03-28T02:00:00Z", RUNS),
                ("2026-03-29T00:59:59Z", WAITS),
                ("2026-03-29T01:00:00Z", RUNS),
                ("2026-03-29T02:00:00Z", WAITS),
                ("2026-03-30T01:00:00Z", RUNS),
            ],
        },
        Row {
            what: "six",
            time: "06:00",
            start: "2026-03-27T20:00:00Z",
            looks: &[
                ("2026-03-28T05:00:00Z", RUNS),
                ("2026-03-29T03:59:59Z", WAITS),
                ("2026-03-29T04:00:00Z", RUNS),
                ("2026-03-29T05:00:00Z", WAITS),
            ],
        },
        // Two dates in Madrid, and both moments have the same date in UTC.
        Row {
            what: "half past one",
            time: "01:30",
            start: "2026-03-28T20:00:00Z",
            looks: &[
                ("2026-03-29T00:30:00Z", RUNS),
                ("2026-03-29T23:30:00Z", RUNS),
            ],
        },
    ]);
}

#[test]
fn the_night_with_twenty_five_hours() {
    check(&[
        Row {
            what: "three",
            time: "03:00",
            start: "2026-10-23T20:00:00Z",
            looks: &[
                ("2026-10-24T01:00:00Z", RUNS),
                ("2026-10-25T01:00:00Z", WAITS),
                ("2026-10-25T01:59:59Z", WAITS),
                ("2026-10-25T02:00:00Z", RUNS),
                ("2026-10-26T02:00:00Z", RUNS),
            ],
        },
        Row {
            what: "six",
            time: "06:00",
            start: "2026-10-23T20:00:00Z",
            looks: &[
                ("2026-10-24T04:00:00Z", RUNS),
                ("2026-10-25T04:00:00Z", WAITS),
                ("2026-10-25T05:00:00Z", RUNS),
            ],
        },
    ]);
}

#[test]
fn a_time_that_comes_twice_or_never_runs_the_job_once() {
    check(&[
        Row {
            what: "twice, in the middle",
            time: "02:30",
            start: "2026-10-24T20:00:00Z",
            looks: &[
                ("2026-10-25T00:29:59Z", WAITS),
                ("2026-10-25T00:30:00Z", RUNS),
                ("2026-10-25T01:00:00Z", WAITS),
                ("2026-10-25T01:30:00Z", WAITS),
                ("2026-10-26T01:29:59Z", WAITS),
                ("2026-10-26T01:30:00Z", RUNS),
            ],
        },
        Row {
            what: "twice, at the first minute",
            time: "02:00",
            start: "2026-10-24T20:00:00Z",
            looks: &[
                ("2026-10-25T00:00:00Z", RUNS),
                ("2026-10-25T01:00:00Z", WAITS),
            ],
        },
        // The second 02:30 is not a moment of the job.
        Row {
            what: "twice, a server that starts between the two",
            time: "02:30",
            start: "2026-10-25T00:45:00Z",
            looks: &[
                ("2026-10-25T01:30:00Z", WAITS),
                ("2026-10-26T01:30:00Z", RUNS),
            ],
        },
        Row {
            what: "never, in the middle",
            time: "02:30",
            start: "2026-03-28T20:00:00Z",
            looks: &[
                ("2026-03-29T00:30:00Z", WAITS),
                ("2026-03-29T00:59:59Z", WAITS),
                ("2026-03-29T01:00:00Z", RUNS),
                ("2026-03-29T01:30:00Z", WAITS),
                ("2026-03-30T00:29:59Z", WAITS),
                ("2026-03-30T00:30:00Z", RUNS),
            ],
        },
        Row {
            what: "never, at the last minute",
            time: "02:59",
            start: "2026-03-28T20:00:00Z",
            looks: &[
                ("2026-03-29T00:59:59Z", WAITS),
                ("2026-03-29T01:00:00Z", RUNS),
                ("2026-03-29T01:59:00Z", WAITS),
            ],
        },
    ]);
}

#[test]
fn a_late_start_a_sleep_and_a_clock_that_goes_back() {
    check(&[
        Row {
            what: "a server that starts a minute late",
            time: "06:00",
            start: "2026-11-20T05:01:00Z",
            looks: &[
                ("2026-11-20T05:02:00Z", WAITS),
                ("2026-11-21T04:59:59Z", WAITS),
                ("2026-11-21T05:00:00Z", RUNS),
            ],
        },
        Row {
            what: "a server that starts at the time itself",
            time: "06:00",
            start: "2026-11-20T05:00:00Z",
            looks: &[
                ("2026-11-20T05:00:01Z", WAITS),
                ("2026-11-21T05:00:00Z", RUNS),
            ],
        },
        Row {
            what: "a machine that slept for three nights",
            time: "06:00",
            start: "2026-11-20T12:00:00Z",
            looks: &[
                ("2026-11-23T09:00:00Z", RUNS),
                ("2026-11-23T09:00:01Z", WAITS),
                ("2026-11-24T05:00:00Z", RUNS),
            ],
        },
        // The run of the 21st is made up on the 22nd, which still gets its own.
        Row {
            what: "a machine that wakes before the time of the day",
            time: "06:00",
            start: "2026-11-20T12:00:00Z",
            looks: &[
                ("2026-11-22T02:00:00Z", RUNS),
                ("2026-11-22T05:00:00Z", RUNS),
            ],
        },
        Row {
            what: "back by an hour after the run",
            time: "03:00",
            start: "2026-11-19T20:00:00Z",
            looks: &[
                ("2026-11-20T02:00:00Z", RUNS),
                ("2026-11-20T01:00:00Z", WAITS),
                ("2026-11-20T02:00:00Z", WAITS),
                ("2026-11-21T02:00:00Z", RUNS),
            ],
        },
        // The clock was wrong by days: the job does not wait until it has caught up.
        Row {
            what: "back by a week before the run",
            time: "03:00",
            start: "2026-11-27T12:00:00Z",
            looks: &[
                ("2026-11-20T01:00:00Z", WAITS),
                ("2026-11-20T02:00:00Z", RUNS),
            ],
        },
        // The job has not run on this earlier date.
        Row {
            what: "back by a week after the run",
            time: "03:00",
            start: "2026-11-27T01:00:00Z",
            looks: &[
                ("2026-11-27T02:00:00Z", RUNS),
                ("2026-11-20T01:00:00Z", WAITS),
                ("2026-11-20T02:00:00Z", RUNS),
                ("2026-11-26T02:00:00Z", RUNS),
                // It has run on this date before the clock went back.
                ("2026-11-27T02:00:00Z", WAITS),
            ],
        },
    ]);
}

#[test]
fn a_run_that_fails_or_takes_too_long_waits_for_the_next_day() {
    let stage = Stage::new("2026-11-19T20:00:00Z");
    let lines = run(async {
        let in_job = stage.clone();
        let _job = at_madrid_time(4, 0, "forecast", move || {
            in_job.note("forecast");
            let number = in_job.runs().len();
            // This one panics before there is a future.
            assert!(number != 2, "{SECRET}");
            async move {
                match number {
                    1 => Err(AppError::new(ErrorCode::NotFound, SECRET)),
                    3 => panic!("{SECRET}"),
                    4 => Err(broken()),
                    5 => {
                        sleep(Duration::from_secs(60)).await;
                        Ok(())
                    }
                    _ => Ok(()),
                }
            }
        })
        .start(stage.clock());
        a_look().await;
        for day in 20..=23 {
            stage.look_at(&format!("2026-11-{day}T03:00:00Z")).await;
            // Nothing runs until the next day, also not when the worker would start again.
            a_look().await;
            stage.look_at(&format!("2026-11-{day}T23:00:00Z")).await;
        }
        // The fifth run ends after the time of the next day, which is left out.
        stage.look_at("2026-11-24T03:00:00Z").await;
        stage.look_at("2026-11-25T03:30:00Z").await;
        sleep(Duration::from_secs(60)).await;
        a_look().await;
        stage.look_at("2026-11-26T03:00:00Z").await;
    });

    let days = [20, 21, 22, 23, 24, 26];
    let expected = days.map(|day| at(&format!("2026-11-{day}T03:00:00Z")));
    let runs: Vec<_> = stage.runs().into_iter().map(|(_, time)| time).collect();
    assert_eq!(runs, expected);
    assert_eq!(
        failures(&lines, "night job failed", "forecast"),
        ["not_found", "internal", "internal", "internal"].map(|code| (json!(ERROR), json!(code)))
    );
    assert!(!has_secret(&lines), "the log has the text of an error");
}
