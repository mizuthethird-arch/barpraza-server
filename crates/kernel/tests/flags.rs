//! Feature flags: how long an answer is kept, what a broken source does, and who reads.
//! The clock is paused, so nobody waits for the seconds.

#[allow(dead_code)] // Each test program uses only a part of these.
mod http_tools;

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::Mutex;
use std::time::Duration;

use contracts::ports::ops::FlagSource;
use contracts::ports::{PortError, PortFuture};
use http_tools::run_within;
use kernel::flags::Flags;
use kernel::workers::lock;
use serde_json::Value;
use tokio::time::{Instant, sleep, timeout};

const SECRET: &str = "leak-me";
const WARN: u64 = 40;

/// What the source does with a question.
#[derive(Clone, Copy, Debug)]
enum Reply {
    Is(bool),
    /// Answers after this number of milliseconds.
    Slow(u64, bool),
    Fails,
    SlowFails(u64),
    Panics,
    Hangs,
}

/// Replies for each key as the test has set it, and counts the reads. An unknown key is off.
#[derive(Default)]
struct Source {
    replies: Mutex<HashMap<String, Reply>>,
    reads: Mutex<HashMap<String, usize>>,
}

impl Source {
    fn set(&self, key: &str, reply: Reply) {
        lock(&self.replies).insert(key.to_string(), reply);
    }

    fn reads(&self, key: &str) -> usize {
        lock(&self.reads).get(key).copied().unwrap_or(0)
    }
}

impl FlagSource for Source {
    fn is_enabled<'a>(&'a self, key: &'a str) -> PortFuture<'a, bool> {
        *lock(&self.reads).entry(key.to_string()).or_default() += 1;
        let reply = lock(&self.replies).get(key).copied();
        Box::pin(async move {
            match reply.unwrap_or(Reply::Is(false)) {
                Reply::Is(answer) => Ok(answer),
                Reply::Slow(millis, answer) => {
                    sleep(Duration::from_millis(millis)).await;
                    Ok(answer)
                }
                Reply::Fails => Err(PortError::Refused(SECRET.to_string())),
                Reply::SlowFails(millis) => {
                    sleep(Duration::from_millis(millis)).await;
                    Err(PortError::Refused(SECRET.to_string()))
                }
                Reply::Panics => panic!("{SECRET}"),
                Reply::Hangs => std::future::pending().await,
            }
        })
    }
}

fn flags() -> (Arc<Source>, Arc<Flags>) {
    let source = Arc::new(Source::default());
    let flags = Arc::new(Flags::new(source.clone()));
    (source, flags)
}

/// Runs a test with a paused clock and gives its log.
fn run(test: impl Future<Output = ()>) -> Vec<Value> {
    run_within(Duration::from_secs(3600), "info", async {
        tokio::time::pause();
        test.await;
    })
}

async fn pass(millis: u64) {
    sleep(Duration::from_millis(millis)).await;
}

#[test]
fn an_answer_is_kept_for_thirty_seconds() {
    run(async {
        let (source, flags) = flags();
        source.set("a", Reply::Is(true));
        assert!(flags.is_enabled("a").await, "the first answer");
        source.set("a", Reply::Is(false));
        pass(29_900).await;
        assert!(flags.is_enabled("a").await, "29.9 s later");
        assert_eq!(source.reads("a"), 1, "reads in the first 30 s");

        // Another key has its own answer and its own 30 s.
        source.set("b", Reply::Is(true));
        assert!(flags.is_enabled("b").await, "the other key");
        pass(200).await;
        assert!(!flags.is_enabled("a").await, "30.1 s later");
        assert!(flags.is_enabled("b").await, "the other key, 0.2 s later");
        assert_eq!((source.reads("a"), source.reads("b")), (2, 1), "reads");

        // "off" is an answer like "on".
        source.set("a", Reply::Is(true));
        pass(29_900).await;
        assert!(!flags.is_enabled("a").await, "off, 29.9 s later");

        // The 30 s count from the end of a read, also of one that fails.
        for (key, slow) in [
            ("slow", Reply::Slow(4_000, true)),
            ("slow and broken", Reply::SlowFails(4_000)),
        ] {
            source.set(key, slow);
            let first = flags.is_enabled(key).await;
            pass(29_900).await;
            assert_eq!(flags.is_enabled(key).await, first, "{key}");
            assert_eq!(source.reads(key), 1, "{key}: 29.9 s after the end");
            pass(200).await;
            flags.is_enabled(key).await;
            assert_eq!(source.reads(key), 2, "{key}: 30.1 s after the end");
        }
    });
}

#[test]
fn a_source_that_fails_changes_no_answer() {
    let mut faults = Vec::new();
    // what the source does, and the longest time that the caller waits for it
    let rows = [
        (Reply::Fails, 100),
        (Reply::Panics, 100),
        (Reply::Hangs, 5_100),
        (Reply::Slow(5_100, true), 5_100),
        (Reply::Slow(5_100, false), 5_100),
    ];
    for (reply, longest) in rows {
        for before in [None, Some(true), Some(false)] {
            let lines = run(async {
                let (source, flags) = flags();
                if let Some(answer) = before {
                    source.set("a", Reply::Is(answer));
                    flags.is_enabled("a").await;
                    pass(30_100).await;
                }
                source.set("a", reply);
                let started = Instant::now();
                let answer = timeout(Duration::from_secs(20), flags.is_enabled("a")).await;
                let took = started.elapsed();
                if answer != Ok(before.unwrap_or(false)) {
                    faults.push(format!("{reply:?} after {before:?}: {answer:?}"));
                }
                if took > Duration::from_millis(longest) {
                    faults.push(format!("{reply:?} after {before:?}: took {took:?}"));
                }

                // It answers again.
                let next = !before.unwrap_or(false);
                source.set("a", Reply::Is(next));
                pass(30_100).await;
                if flags.is_enabled("a").await != next {
                    faults.push(format!("{reply:?} after {before:?}: it stays so"));
                }
            });
            let warnings = lines.iter().filter(|line| line["level"] == WARN).count();
            if warnings != 1 {
                faults.push(format!("{reply:?} after {before:?}: {warnings} warnings"));
            }
            if lines.iter().any(|line| line.to_string().contains(SECRET)) {
                faults.push(format!("{reply:?} after {before:?}: the log has the text"));
            }
        }
    }
    // A slow answer within the 5 s counts.
    let lines = run(async {
        let (source, flags) = flags();
        source.set("a", Reply::Slow(4_900, true));
        if !flags.is_enabled("a").await {
            faults.push("an answer after 4.9 s does not count".to_string());
        }
    });
    if !lines.is_empty() {
        faults.push(format!("a good read logs {lines:?}"));
    }
    assert!(faults.is_empty(), "{faults:#?}");
}

#[test]
fn one_caller_reads_and_the_others_do_not_wait_for_a_new_answer() {
    run(async {
        let (source, flags) = flags();
        let ask = |key: &'static str| {
            let flags = flags.clone();
            tokio::spawn(async move { flags.is_enabled(key).await })
        };
        let moment = Duration::from_millis(10);

        // While there is no answer yet, all wait for the first read.
        source.set("a", Reply::Slow(2_000, true));
        let callers = [ask("a"), ask("a"), ask("a")];
        pass(1_000).await;
        // A key that is read does not hold up another one.
        source.set("b", Reply::Is(true));
        let other = timeout(moment, flags.is_enabled("b")).await;
        assert_eq!(other, Ok(true), "another key during a read");
        for caller in callers {
            assert!(
                caller.await.expect("no panic"),
                "a caller of the first read"
            );
        }
        assert_eq!(source.reads("a"), 1, "three callers, one read");

        // Later one caller reads, and the others get the old answer at once.
        source.set("a", Reply::Slow(2_000, false));
        pass(30_100).await;
        let reader = ask("a");
        pass(1_000).await;
        for _ in 0..2 {
            let old = timeout(moment, flags.is_enabled("a")).await;
            assert_eq!(old, Ok(true), "the old answer during a read");
        }
        assert!(
            !reader.await.expect("no panic"),
            "the reader gets the new one"
        );
        assert!(!flags.is_enabled("a").await, "after the read");
        assert_eq!(source.reads("a"), 2, "one more read");

        // A reader that leaves changes nothing: the next caller reads.
        source.set("a", Reply::Slow(2_000, true));
        pass(30_100).await;
        let reader = ask("a");
        pass(1_000).await;
        reader.abort();
        pass(10).await;
        assert!(flags.is_enabled("a").await, "the next caller reads");

        // So it is during the first read: one of those who wait goes on.
        source.set("c", Reply::Slow(2_000, true));
        let first = ask("c");
        pass(500).await;
        let second = ask("c");
        pass(500).await;
        first.abort();
        let answer = timeout(Duration::from_secs(10), second).await;
        let answer = answer.expect("the second caller gets an answer");
        assert!(
            answer.expect("no panic"),
            "the second caller after the first left"
        );

        // And so it goes on, however many of them leave one after the other.
        source.set("d", Reply::Slow(2_000, true));
        let leaving = [ask("d"), ask("d"), ask("d")];
        let last = ask("d");
        for caller in leaving {
            pass(1_000).await;
            caller.abort();
        }
        let answer = timeout(Duration::from_secs(10), last).await;
        let answer = answer.expect("the fourth caller gets an answer");
        assert!(
            answer.expect("no panic"),
            "the fourth caller after three left"
        );

        // "off" after a failed first read is an old answer like any other.
        source.set("e", Reply::Fails);
        assert!(!flags.is_enabled("e").await, "a failed first read");
        source.set("e", Reply::Slow(2_000, true));
        pass(31_000).await;
        let reader = ask("e");
        pass(1_000).await;
        let old = timeout(moment, flags.is_enabled("e")).await;
        assert_eq!(old, Ok(false), "during the read after a failed first one");
        assert!(reader.await.expect("no panic"), "the reader after it");
    });
}
