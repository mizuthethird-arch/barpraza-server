//! Repeated jobs without a time of day, how a job stops, and the lock. Only the test of the lock
//! needs a database; all others run with a paused clock.

mod common;
#[allow(dead_code)] // Each test program uses only a part of these.
mod http_tools;
#[allow(dead_code)]
mod jobs_tools;

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use http_tools::run_within;
use jobs_tools::{ERROR, SECRET, Stage, WARN, at, broken, failures, has_secret, lines_of};
use kernel::AppError;
use kernel::db::{DbPool, create_pool};
use kernel::error::ErrorCode;
use kernel::jobs::{Counts, JobRun, at_madrid_time, daily_job, with_lock, worker};
use kernel::workers::{Workers, lock};
use serde_json::{Value, json};
use tokio::sync::oneshot;
use tokio::time::{Instant, sleep, timeout};

const DAY: Duration = Duration::from_secs(24 * 60 * 60);
const HOUR: Duration = Duration::from_secs(60 * 60);
const SECOND: Duration = Duration::from_secs(1);

/// Counts the runs of a job.
#[derive(Clone, Default)]
struct Runs(Arc<AtomicUsize>);

impl Runs {
    /// The number of this run. The first one is 1.
    fn next(&self) -> usize {
        self.0.fetch_add(1, Ordering::SeqCst) + 1
    }

    fn started(&self) -> usize {
        self.0.load(Ordering::SeqCst)
    }
}

/// Runs a test with a paused clock and gives its log.
fn run(test: impl Future<Output = ()>) -> Vec<Value> {
    run_within(DAY * 30, "info", async {
        tokio::time::pause();
        test.await;
    })
}

#[test]
fn a_daily_job_runs_at_once_and_then_every_day() {
    let runs = Runs::default();
    let lines = run(async {
        let counter = runs.clone();
        // Nobody keeps the handle: the job goes on without it.
        let _ = daily_job("retention", true, move || {
            let number = counter.next();
            async move {
                // The day counts from the start of a run and not from its end.
                sleep(HOUR * 2).await;
                let deleted = if number == 1 { 2 } else { 0 };
                Ok(vec![("deleted", deleted), ("kept", 7)])
            }
        });
        sleep(SECOND).await;
        assert_eq!(runs.started(), 1, "at the start");
        sleep(DAY - SECOND * 2).await;
        assert_eq!(runs.started(), 1, "a second before the next day");
        sleep(SECOND * 2).await;
        assert_eq!(runs.started(), 2, "a day later");
        sleep(DAY).await;
        assert_eq!(runs.started(), 3, "two days later");
        // The third run ends, and its line is written.
        sleep(HOUR * 3).await;
    });

    let lines = lines_of(&lines, "daily job ran", "retention");
    let counts: Vec<_> = lines.iter().map(|line| line["counts"].clone()).collect();
    let later = json!({ "deleted": 0, "kept": 7 });
    assert_eq!(
        counts,
        [json!({ "deleted": 2, "kept": 7 }), later.clone(), later]
    );
}

#[test]
fn a_failed_run_is_logged_and_the_next_one_comes_a_day_later() {
    let runs = Runs::default();
    let lines = run(async {
        let counter = runs.clone();
        let _job = daily_job("panics", true, move || {
            let number = counter.next();
            // This one panics before there is a future.
            assert!(number != 2, "{SECRET}");
            async move {
                match number {
                    1 => Err(AppError::new(ErrorCode::NotFound, SECRET)),
                    3 => panic!("{SECRET}"),
                    4 => Err(broken()),
                    _ => Ok(Counts::new()),
                }
            }
        });
        for number in 1..=5 {
            sleep(SECOND / 2).await;
            assert_eq!(runs.started(), number, "day {number}");
            // A panic of a run is no fault of the worker: /readyz does not name it. No other test has
            // a job with this name: their jobs end with their runtime and stay in the list.
            let stopped = Workers::stopped();
            let is_named = stopped.iter().any(|name| name.contains("panics"));
            assert!(!is_named, "day {number}: {stopped:?}");
            sleep(DAY - SECOND).await;
            assert_eq!(runs.started(), number, "the end of day {number}");
            sleep(SECOND / 2).await;
        }
    });

    let codes = ["not_found", "internal", "internal", "internal"];
    assert_eq!(
        failures(&lines, "daily job failed", "panics"),
        codes.map(|code| (json!(ERROR), json!(code)))
    );
    let good = lines_of(&lines, "daily job ran", "panics");
    // The fifth run, and the sixth one at the end of the test when it has come.
    assert!(!good.is_empty(), "the good run is logged");
    assert_eq!(good[0]["counts"], json!({}), "nothing counted");
    assert!(!has_secret(&lines), "the log has the text of an error");
}

#[test]
fn a_job_that_is_off_never_runs_and_says_so_once() {
    let runs = Runs::default();
    let lines = run(async {
        let counter = runs.clone();
        let job = daily_job("retention", false, move || {
            counter.next();
            async { Ok(Counts::new()) }
        });
        sleep(DAY * 2 + SECOND).await;
        let stopped = timeout(SECOND, job.stop()).await;
        assert!(stopped.is_ok(), "a job that is off stops at once");
    });

    assert_eq!(runs.started(), 0);
    let lines = lines_of(&lines, "daily job is off", "retention");
    let levels: Vec<_> = lines.iter().map(|line| &line["level"]).collect();
    assert_eq!(levels, [&json!(WARN)], "one warning");
}

#[test]
fn a_worker_waits_its_interval_before_each_run() {
    const INTERVAL: Duration = Duration::from_secs(60);
    const LONG: Duration = Duration::from_secs(100);

    let runs = Runs::default();
    let lines = run(async {
        let counter = runs.clone();
        let _job = worker("sweeper", INTERVAL, move || {
            let number = counter.next();
            async move {
                match number {
                    // Longer than the interval: the second run must wait for its end.
                    1 => sleep(LONG).await,
                    2 => return Err(AppError::new(ErrorCode::NotFound, SECRET)),
                    3 => panic!("{SECRET}"),
                    _ => {}
                }
                Ok(())
            }
        });
        // The time from one run to the next.
        let waits = [INTERVAL, LONG + INTERVAL, INTERVAL, INTERVAL];
        sleep(SECOND / 2).await;
        for (before, wait) in waits.into_iter().enumerate() {
            sleep(wait - SECOND).await;
            assert_eq!(runs.started(), before, "before run {}", before + 1);
            sleep(SECOND).await;
            assert_eq!(runs.started(), before + 1, "run {}", before + 1);
        }
    });

    assert_eq!(
        failures(&lines, "job failed", "sweeper"),
        ["not_found", "internal"].map(|code| (json!(ERROR), json!(code)))
    );
    assert!(!has_secret(&lines), "the log has the text of an error");
}

/// How long a run lasts in the test of `stop()`: so long that a limit inside of `stop()` would show.
const RUN: Duration = HOUR;

/// Starts one form of job. Each run of it lasts an hour, and then it ends well or fails. The night
/// job waits for its time.
fn start_form(form: &str, stage: &Stage, ends_well: bool) -> JobRun {
    let in_run = stage.clone();
    let run = move || {
        in_run.note("run");
        async move {
            sleep(RUN).await;
            if ends_well { Ok(()) } else { Err(broken()) }
        }
    };
    match form {
        "daily" => daily_job("daily", true, move || {
            let run = run();
            async { run.await.map(|()| Counts::new()) }
        }),
        "worker" => worker("worker", SECOND, run),
        _ => at_madrid_time(3, 0, "night", run).start(stage.clock()),
    }
}

#[test]
fn stop_waits_for_the_run_in_progress_and_no_other_one_comes() {
    let mut faults = Vec::new();
    for form in ["daily", "worker", "night"] {
        run(async {
            // In the first run, which began in the last 5 s.
            let stage = Stage::new("2026-11-20T00:00:00Z");
            let job = start_form(form, &stage, true);
            sleep(SECOND / 10).await;
            stage.clock.set(at("2026-11-20T02:00:00Z"));
            sleep(SECOND * 4).await;
            let before = stage.runs().len();
            let started = Instant::now();
            // Two callers at once, and a third one later.
            let both = async { tokio::join!(job.stop(), job.stop()) };
            let _ = timeout(RUN * 2, both).await;
            let took = started.elapsed();
            if before != 1 || took < RUN - SECOND * 5 || took > RUN {
                faults.push(format!("{form}: {before} runs, stop took {took:?}"));
            }
            if timeout(SECOND, job.stop()).await.is_err() {
                faults.push(format!("{form}: the third stop hangs"));
            }
            stage.clock.set(at("2026-11-21T02:00:00Z"));
            sleep(DAY * 2).await;
            let runs = stage.runs().len();
            if runs != 1 {
                faults.push(format!("{form}: {runs} runs after the stop"));
            }

            // While the job waits: the worker for its first run, the others for their time.
            let stage = Stage::new("2026-11-20T00:00:00Z");
            let job = start_form(form, &stage, true);
            let wait = if form == "daily" { RUN * 2 } else { SECOND / 2 };
            sleep(wait).await;
            let before = stage.runs().len();
            if timeout(SECOND / 10, job.stop()).await.is_err() {
                faults.push(format!("{form}: stop waits although nothing runs"));
            }
            sleep(DAY * 2).await;
            if stage.runs().len() != before {
                faults.push(format!("{form}: a run after a stop between two runs"));
            }

            // After a run that failed. The next one of the worker would start half a second later.
            let stage = Stage::new("2026-11-20T00:00:00Z");
            let job = start_form(form, &stage, false);
            sleep(SECOND / 10).await;
            stage.clock.set(at("2026-11-20T02:00:00Z"));
            sleep(RUN + SECOND * 14 / 10).await;
            let before = stage.runs().len();
            let in_time = timeout(SECOND / 10, job.stop()).await.is_ok();
            if before != 1 || !in_time {
                faults.push(format!(
                    "{form}: {before} runs, one failed, stop in time: {in_time}"
                ));
            }

            // Without its handle a job goes on.
            let stage = Stage::new("2026-11-20T00:00:00Z");
            let _ = start_form(form, &stage, true);
            sleep(SECOND / 10).await;
            stage.clock.set(at("2026-11-20T02:00:00Z"));
            sleep(SECOND * 4).await;
            let runs = stage.runs().len();
            if runs != 1 {
                faults.push(format!("{form}: {runs} runs without the handle"));
            }
        });
    }
    assert!(faults.is_empty(), "{faults:#?}");
}

/// What a caller of `with_lock` got: a value, "no lock", or the code of the error.
fn outcome(result: Result<Option<u32>, AppError>) -> String {
    match result {
        Ok(Some(value)) => value.to_string(),
        Ok(None) => "no lock".to_string(),
        Err(error) => error.code.as_str().to_string(),
    }
}

/// Asks the server about the lock on a connection of this pool.
async fn is_true(pool: &DbPool, question: &'static str, name: &str) -> bool {
    let answer: Option<i64> = sqlx::query_scalar(question)
        .bind(name)
        .fetch_one(pool)
        .await
        .expect("the question is answered");
    answer == Some(1)
}

const IS_FREE: &str = "SELECT IS_FREE_LOCK(?)";
const IS_MINE: &str = "SELECT IS_USED_LOCK(?) = CONNECTION_ID()";

#[test]
fn only_one_caller_at_a_time_has_a_lock() {
    run_within(Duration::from_secs(60), "silent", async {
        let db = common::database(file!(), "only_one_caller_at_a_time_has_a_lock").await;
        // One connection for the lock and one for the work.
        let pool = create_pool(&db.config(2));
        let other = create_pool(&db.config(4));
        let name = format!("{}.close", db.name);

        let (started, has_started) = oneshot::channel();
        let (finish, finished) = oneshot::channel::<()>();
        let first = async {
            let work = async {
                let is_mine = is_true(&pool, IS_MINE, &name).await;
                started.send(is_mine).expect("the test listens");
                finished.await.expect("the test says when");
                Ok(1)
            };
            let result = with_lock(&pool, &name, work).await;
            // Asked at once: the lock is free before the caller gets its value.
            (outcome(result), is_true(&other, IS_FREE, &name).await)
        };
        let second = async {
            let is_mine = has_started.await.expect("the work of the first one runs");
            assert!(!is_mine, "the work does not get the connection of the lock");

            let begun = Instant::now();
            let called = Mutex::new(false);
            let work = async {
                *lock(&called) = true;
                Ok(2)
            };
            let same = outcome(with_lock(&other, &name, work).await);
            assert_eq!(same, "no lock", "the same name");
            assert!(!*lock(&called), "the work runs without the lock");
            assert!(begun.elapsed() < SECOND * 10, "it waits for the lock");

            let another = format!("{name}.another");
            let another = with_lock(&other, &another, async { Ok(3) }).await;
            assert_eq!(outcome(another), "3", "another name");
            finish.send(()).expect("the first one waits");
        };
        let (first, ()) = tokio::join!(first, second);
        assert_eq!(first, ("1".to_string(), true), "the value, and a free lock");

        // An error of the work goes to the caller, and the lock is free all the same.
        let work = async { Err(AppError::new(ErrorCode::NotFound, "no")) };
        let failed = outcome(with_lock(&pool, &name, work).await);
        assert_eq!(failed, "not_found", "the error of the work");
        assert!(is_true(&other, IS_FREE, &name).await, "free after an error");
        let again = outcome(with_lock(&other, &name, async { Ok(4) }).await);
        assert_eq!(again, "4", "the next caller");

        // Without an answer of the database nobody knows who has the lock.
        pool.close().await;
        let closed = outcome(with_lock(&pool, &name, async { Ok(5) }).await);
        assert_ne!(closed, "5", "the work runs without a database");
        assert_ne!(closed, "no lock", "a lost database is an error");
    });
}
