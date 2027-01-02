//! `first_run_at`: a time of day for each `daily_job`, and its last run in the bus. The setting
//! belongs to the process, so these tests have a program of their own, and `run` lets only one run
//! at a time.

mod common;
#[allow(dead_code)] // Each test program uses only a part of these.
mod http_tools;
#[allow(dead_code)]
mod jobs_tools;

use std::path::Path;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use http_tools::run_within;
use jobs_tools::{SECRET, Stage, WARN, at, broken, failures, has_secret, lines_of};
use kernel::db::{DbPool, create_bus_pool};
use kernel::jobs::{Counts, JobRun, daily_job, first_run_at};
use kernel::migrate::run_migrations;
use serde_json::Value;
use tokio::task::{spawn_blocking, yield_now};
use tokio::time::{advance, pause};

const BUS_MIGRATIONS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/migrations_bus");

/// Runs a test with a paused clock that only `a_look` moves, and gives its log.
fn run(test: impl Future<Output = ()>) -> Vec<Value> {
    run_within(Duration::from_secs(3600), "info", async {
        // A paused clock jumps to the next timer as soon as all tasks wait, also when they wait for
        // MySQL: then every read through a pool ends in a timeout. It does not jump while a
        // blocking task runs, so this one waits until the test is over.
        let (held, released) = mpsc::channel::<()>();
        spawn_blocking(move || released.recv());
        pause();
        test.await;
        drop(held);
    })
}

/// Lets the jobs work and MySQL answer for this real time. The paused clock stands still.
async fn work_for(time: Duration) {
    let started = Instant::now();
    while started.elapsed() < time {
        yield_now().await;
    }
}

/// Real time for what a job asks MySQL at its start and after a run.
const MYSQL: Duration = Duration::from_millis(50);

/// Moves the paused clock by a little more than a second, so that each job looks at its own clock.
async fn a_look() {
    advance(Duration::from_millis(1_100)).await;
    work_for(Duration::from_millis(25)).await;
}

/// An empty bus.
async fn bus(name: &str) -> DbPool {
    let pool = create_bus_pool(&common::database(file!(), name).await.config(4));
    run_migrations(&pool, Path::new(BUS_MIGRATIONS))
        .await
        .expect("migrations_bus makes the tables of the bus");
    pool
}

/// The last good run of a job, as the bus has it: UTC, without a zone.
async fn write_last_run(bus: &DbPool, job: &str, time: &str) {
    sqlx::query("INSERT INTO job_runs (name, last_run_at) VALUES (?, ?)")
        .bind(job)
        .bind(time)
        .execute(bus)
        .await
        .expect("the run is written");
}

/// Waits up to 3 s until the bus has these last runs, such as "first 2026-11-21 04:00:00.000".
async fn wait_for_last_runs(bus: &DbPool, expected: &[&str]) {
    let started = Instant::now();
    loop {
        let query = "SELECT CONCAT(name, ' ', last_run_at) FROM job_runs ORDER BY name";
        let found = common::texts(bus, query).await;
        if found == expected {
            return;
        }
        let in_time = started.elapsed() < Duration::from_secs(3);
        assert!(in_time, "{found:?} is not {expected:?}");
        yield_now().await;
    }
}

/// A job that only notes its runs.
fn job(stage: &Stage, name: &'static str) -> JobRun {
    let stage = stage.clone();
    daily_job(name, true, move || {
        stage.note(name);
        async { Ok(Counts::new()) }
    })
}

/// Sets the clock to each time, and checks which jobs run there. `seen` is the number of the runs
/// that were checked before. A run too many shows at the next step without a run.
async fn check_steps(stage: &Stage, seen: &mut usize, steps: &[(&str, &[&str])]) {
    for (time, expected) in steps {
        stage.clock.set(at(time));
        a_look().await;
        let started = Instant::now();
        while stage.runs().len() < *seen + expected.len() {
            if started.elapsed() > Duration::from_secs(3) {
                break;
            }
            a_look().await;
        }
        if !expected.is_empty() {
            work_for(MYSQL).await;
        }
        let all = stage.runs();
        let mut new: Vec<_> = all[*seen..].iter().map(|(name, _)| name.as_str()).collect();
        new.sort_unstable();
        assert_eq!(new, *expected, "at {time}");
        *seen = all.len();
    }
}

/// A job at 05:00 of Madrid with a clock of its own. The steps are those of `check_steps`.
struct Row {
    job: &'static str,
    start: &'static str,
    last_run: Option<&'static str>,
    steps: &'static [(&'static str, &'static [&'static str])],
}

/// Checks each row with a job that only notes its runs.
async fn check_rows(bus: &DbPool, rows: &[Row]) {
    for row in rows {
        if let Some(time) = row.last_run {
            write_last_run(bus, row.job, time).await;
        }
        let stage = Stage::new(row.start);
        first_run_at(5, 0, stage.clock(), bus.clone());
        let _job = job(&stage, row.job);
        work_for(MYSQL).await;
        check_steps(&stage, &mut 0, row.steps).await;
    }
}

// Friday 22:00 in Madrid is 21:00 in UTC, and 05:00 is 04:00.
const FRIDAY_EVENING: &str = "2026-11-20T21:00:00Z";

#[test]
fn after_a_run_in_the_last_day_the_jobs_start_one_minute_apart_at_their_time() {
    let lines = run(async {
        let stage = Stage::new(FRIDAY_EVENING);
        let bus = bus("after_a_run_in_the_last_day").await;
        // 23 h 59 min before the start still counts.
        for (name, time) in [
            ("first", "2026-11-20 04:00:00"),
            ("fails", "2026-11-20 04:01:00"),
            ("third", "2026-11-19 21:01:00"),
        ] {
            write_last_run(&bus, name, time).await;
        }

        // The second call replaces the first one and begins to count again. A job that was made
        // before keeps its own setting.
        first_run_at(9, 30, stage.clock(), bus.clone());
        let _replaced = job(&stage, "replaced");
        first_run_at(5, 0, stage.clock(), bus.clone());
        let in_first = stage.clone();
        let _first = daily_job("first", true, move || {
            in_first.note("first");
            // The run lasts 5 s by this clock, and the bus must get its start.
            in_first.clock.advance(Duration::from_secs(5));
            async { Ok(vec![("deleted", 1)]) }
        });
        let off = daily_job("off", false, || async { Ok(Counts::new()) });
        let in_fails = stage.clone();
        let _fails = daily_job("fails", true, move || {
            in_fails.note("fails");
            async { Err(broken()) }
        });
        let _third = job(&stage, "third");
        // The jobs read the bus and look for the first time.
        work_for(MYSQL).await;
        a_look().await;
        let mut seen = 0;
        off.stop().await;

        check_steps(
            &stage,
            &mut seen,
            &[
                ("2026-11-20T21:59:59Z", &[]),
                // An hour after the start, in the minute 0 of its own setting.
                ("2026-11-20T22:00:00Z", &["replaced"]),
                ("2026-11-20T22:03:00Z", &[]),
                ("2026-11-21T03:59:59Z", &[]),
                ("2026-11-21T04:00:00Z", &["first"]),
                ("2026-11-21T04:00:59Z", &[]),
                ("2026-11-21T04:01:00Z", &["fails"]),
                ("2026-11-21T04:01:59Z", &[]),
                ("2026-11-21T04:02:00Z", &["third"]),
                ("2026-11-21T08:30:00Z", &["replaced"]),
            ],
        )
        .await;
        wait_for_last_runs(
            &bus,
            &[
                // A failed run is not written.
                "fails 2026-11-20 04:01:00.000",
                "first 2026-11-21 04:00:00.000",
                "replaced 2026-11-21 08:30:00.000",
                "third 2026-11-21 04:02:00.000",
            ],
        )
        .await;
        // The next day, also after a failed run.
        check_steps(
            &stage,
            &mut seen,
            &[
                ("2026-11-22T04:02:00Z", &["fails", "first", "third"]),
                ("2026-11-22T04:02:30Z", &[]),
                // The clock goes back by a few minutes, and the time comes again.
                ("2026-11-22T03:59:00Z", &[]),
                ("2026-11-22T04:00:00Z", &["first"]),
            ],
        )
        .await;

        // The time is that of Madrid, also in the nights when the offset changes.
        check_rows(
            &bus,
            &[
                Row {
                    job: "twenty-five hours",
                    start: "2026-10-24T02:30:00Z",
                    last_run: Some("2026-10-24 02:00:00"),
                    steps: &[
                        ("2026-10-24T03:00:00Z", &["twenty-five hours"]),
                        ("2026-10-25T03:00:00Z", &[]),
                        ("2026-10-25T04:00:00Z", &["twenty-five hours"]),
                    ],
                },
                Row {
                    job: "twenty-three hours",
                    start: "2027-03-27T12:00:00Z",
                    last_run: Some("2027-03-27 04:00:00"),
                    steps: &[
                        ("2027-03-28T02:59:59Z", &[]),
                        ("2027-03-28T03:00:00Z", &["twenty-three hours"]),
                    ],
                },
            ],
        )
        .await;
    });

    assert_eq!(failures(&lines, "daily job failed", "fails").len(), 2);
    assert_eq!(lines_of(&lines, "daily job ran", "third").len(), 2);
    assert_eq!(lines_of(&lines, "daily job is off", "off").len(), 1);
    assert!(!has_secret(&lines), "the log has {SECRET}");
}

#[test]
fn without_a_run_in_the_last_day_the_jobs_start_after_an_hour_too() {
    let lines = run(async {
        let evening = Stage::new(FRIDAY_EVENING);
        let bus = bus("without_a_run_in_the_last_day").await;
        write_last_run(&bus, "old", "2026-11-18 21:00:00").await;
        write_last_run(&bus, "just over", "2026-11-19 20:59:00").await;
        let broken_bus = self::bus("without_a_run_in_the_last_day, broken").await;
        common::run(&broken_bus, "DROP TABLE job_runs").await;

        first_run_at(5, 0, evening.clock(), bus.clone());
        let mut jobs = Vec::from(["never", "old", "just over"].map(|name| job(&evening, name)));
        // Its row can neither be read nor written.
        first_run_at(5, 30, evening.clock(), broken_bus);
        jobs.push(job(&evening, "no table"));
        // 04:15 in Madrid: the daily time comes before the hour is over.
        let night = Stage::new("2026-11-21T03:15:00Z");
        first_run_at(5, 0, night.clock(), bus.clone());
        jobs.extend([job(&night, "early"), job(&night, "early too")]);
        // The jobs read the bus and look for the first time.
        work_for(MYSQL).await;
        a_look().await;

        check_steps(
            &evening,
            &mut 0,
            &[
                ("2026-11-20T21:59:59Z", &[]),
                ("2026-11-20T22:00:00Z", &["never", "no table"]),
                ("2026-11-20T22:01:00Z", &["old"]),
                ("2026-11-20T22:02:00Z", &["just over"]),
                ("2026-11-21T03:59:59Z", &[]),
                ("2026-11-21T04:00:00Z", &["never"]),
                ("2026-11-21T04:02:00Z", &["just over", "old"]),
                ("2026-11-21T04:30:00Z", &["no table"]),
                ("2026-11-21T22:02:00Z", &[]),
            ],
        )
        .await;
        check_steps(
            &night,
            &mut 0,
            &[
                ("2026-11-21T03:59:59Z", &[]),
                ("2026-11-21T04:00:00Z", &["early"]),
                ("2026-11-21T04:01:00Z", &["early too"]),
                // An hour after the start: they have run.
                ("2026-11-21T04:16:00Z", &[]),
                ("2026-11-22T04:01:00Z", &["early", "early too"]),
            ],
        )
        .await;
        wait_for_last_runs(
            &bus,
            &[
                "early 2026-11-22 04:01:00.000",
                "early too 2026-11-22 04:01:00.000",
                "just over 2026-11-21 04:02:00.000",
                "never 2026-11-21 04:00:00.000",
                "old 2026-11-21 04:02:00.000",
            ],
        )
        .await;

        check_rows(
            &bus,
            &[
                // The hour is over at the daily time: one run for both.
                Row {
                    job: "same moment",
                    start: "2026-11-21T03:00:00Z",
                    last_run: None,
                    steps: &[
                        ("2026-11-21T04:00:00Z", &["same moment"]),
                        ("2026-11-21T05:00:00Z", &[]),
                        ("2026-11-22T04:00:00Z", &["same moment"]),
                    ],
                },
                // A run that the clock has not reached yet counts as none.
                Row {
                    job: "future",
                    start: FRIDAY_EVENING,
                    last_run: Some("2026-12-24 04:00:00"),
                    steps: &[("2026-11-20T22:00:00Z", &["future"])],
                },
            ],
        )
        .await;

        // The first run lasts until the daily time has passed twice: both are skipped.
        let stage = Stage::new(FRIDAY_EVENING);
        first_run_at(5, 0, stage.clock(), bus.clone());
        let in_long = stage.clone();
        let _long = daily_job("long", true, move || {
            in_long.note("long");
            in_long.clock.set(at("2026-11-22T05:00:00Z"));
            async { Ok(Counts::new()) }
        });
        work_for(MYSQL).await;
        check_steps(
            &stage,
            &mut 0,
            &[
                ("2026-11-20T22:00:00Z", &["long"]),
                ("2026-11-22T05:00:00Z", &[]),
                ("2026-11-22T05:00:01Z", &[]),
            ],
        )
        .await;
    });

    assert_eq!(lines_of(&lines, "daily job ran", "no table").len(), 2);
    assert_eq!(warnings(&lines), 3, "one read and two runs without a table");

    // Without a run only the read is told.
    let lines = run(async {
        let stage = Stage::new(FRIDAY_EVENING);
        let bus = bus("without_a_run_in_the_last_day, no run").await;
        common::run(&bus, "DROP TABLE job_runs").await;
        first_run_at(5, 0, stage.clock(), bus);
        let _job = job(&stage, "no run");
        work_for(MYSQL).await;
        check_steps(&stage, &mut 0, &[("2026-11-20T21:59:59Z", &[])]).await;
    });
    assert_eq!(warnings(&lines), 1, "one read without a table");
}

fn warnings(lines: &[Value]) -> usize {
    lines.iter().filter(|line| line["level"] == WARN).count()
}
