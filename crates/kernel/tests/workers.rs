//! Workers that go on after a panic and start again when their task has ended.

use std::collections::HashSet;
use std::sync::{Arc, Mutex, PoisonError, mpsc};
use std::time::Duration;

use kernel::workers::{Worker, guarded, lock, supervise};
use tokio::time::{Instant, sleep, timeout};

use workers::tools::{
    Gate, LOG_LOCK, ROUND, Rounds, SECRET, free, is_stopped, run, run_on_threads, start, wait_for,
};

// In a crate root `mod workers;` alone would mean this very file.
#[path = "workers/mod.rs"]
mod workers;

// the third round runs
#[test]
fn worker_goes_on_after_a_panic() {
    let rounds = Rounds::default();
    let counter = rounds.clone();

    run(async move {
        let worker = supervise("second-round-panics", move || {
            let rounds = counter.clone();
            async move {
                let number = rounds.next();
                sleep(ROUND).await;
                assert_ne!(number, 2, "{SECRET}");
            }
        });
        // The second round ends after 200 ms, and the third one starts 1 s later.
        sleep(Duration::from_millis(1190)).await;
        assert_eq!(rounds.started(), 2, "no pause after the panic");
        sleep(Duration::from_millis(20)).await;
        assert_eq!(rounds.started(), 3, "it did not go on after 1 s");

        // It goes on as before.
        sleep(ROUND).await;
        assert_eq!(rounds.started(), 4);
        assert_eq!(worker.panics(), 1);
        assert!(!is_stopped("second-round-panics"));
        worker.stop().await;
    });
}

// after 1 s, without a restart of the server
#[test]
fn ended_worker_starts_again() {
    run(async {
        let (worker, rounds) = start("ends-once");
        sleep(ROUND / 2).await;
        worker.abort();
        assert_eq!(rounds.started(), 1);

        sleep(Duration::from_millis(990)).await;
        assert_eq!(rounds.started(), 1, "it started before 1 s");

        sleep(Duration::from_millis(20)).await;
        assert_eq!(rounds.started(), 2, "it did not start after 1 s");

        // It goes on as before.
        sleep(ROUND * 2).await;
        assert_eq!(rounds.started(), 4);
        assert_eq!(worker.panics(), 0);
        worker.stop().await;
    });
}

// no poisoned lock
#[test]
fn lock_survives_a_panic() {
    let numbers = Arc::new(Mutex::new(Vec::new()));
    let shared = numbers.clone();

    run(async move {
        let worker = supervise("panics-with-a-lock", move || {
            let numbers = shared.clone();
            async move {
                sleep(ROUND).await;
                let mut numbers = lock(&numbers);
                let number = numbers.len() + 1;
                numbers.push(number);
                assert_ne!(number, 2, "the second round panics");
            }
        });
        // Three rounds and the pause after the panic. stop() waits for the fourth round.
        sleep(Duration::from_secs(1) + ROUND * 3 + ROUND / 2).await;
        worker.stop().await;
    });

    let numbers = numbers.lock().unwrap_or_else(PoisonError::into_inner);
    assert_eq!(*numbers, [1, 2, 3, 4]);
}

// the handle only steers the worker
#[test]
fn worker_goes_on_without_its_handle() {
    run(async {
        // `_` keeps nothing: the handle is dropped at the end of this line.
        let (_, rounds) = start("is-dropped");
        sleep(ROUND * 3 + ROUND / 2).await;
        assert_eq!(rounds.started(), 4);
        assert!(!is_stopped("is-dropped"), "it runs");
    });
}

// stop() waits for the round in progress
#[test]
fn stop_ends_the_worker_after_its_round() {
    let ended = Rounds::default();
    let counter = ended.clone();

    run(async move {
        let worker = supervise("is-stopped", move || {
            let ended = counter.clone();
            async move {
                sleep(ROUND).await;
                ended.next();
            }
        });
        sleep(ROUND * 2 + ROUND / 2).await;
        assert_eq!(ended.started(), 2);

        worker.stop().await;
        assert_eq!(ended.started(), 3, "the round in progress ended");

        sleep(Duration::from_secs(5)).await;
        assert_eq!(ended.started(), 3, "no round follows");
        assert!(!is_stopped("is-stopped"), "it should not run");
    });
}

// a stop() that was given up changes nothing for the next one
#[test]
fn every_stop_waits_for_the_round() {
    let ended = Rounds::default();
    let counter = ended.clone();

    run(async move {
        let worker = supervise("is-stopped-again", move || {
            let ended = counter.clone();
            async move {
                sleep(ROUND).await;
                ended.next();
            }
        });
        sleep(ROUND / 2).await;
        let given_up = timeout(Duration::from_millis(10), worker.stop()).await;
        assert!(given_up.is_err(), "the round goes on");

        worker.stop().await;
        assert_eq!(ended.started(), 1, "the round in progress ended");
        stop_at_once(&worker).await;
    });
}

// stop() while the worker waits to start again: at once, and nothing follows
#[test]
fn stopped_worker_does_not_start_again() {
    run(async {
        let (worker, rounds) = start("stopped-while-it-waits");
        sleep(ROUND / 2).await;
        worker.abort();
        sleep(ROUND).await;

        stop_at_once(&worker).await;

        sleep(Duration::from_secs(5)).await;
        assert_eq!(rounds.started(), 1);
        assert!(!is_stopped("stopped-while-it-waits"));
    });
}

// the same in the pause after a panic
#[test]
fn worker_stops_at_once_in_the_pause_after_a_panic() {
    let rounds = Rounds::default();
    let counter = rounds.clone();

    run(async move {
        let worker = supervise("stopped-after-a-panic", move || {
            let number = counter.next();
            async move {
                assert_ne!(number, 1, "{SECRET}");
                sleep(ROUND).await;
            }
        });
        sleep(ROUND).await;
        assert_eq!(worker.panics(), 1);

        stop_at_once(&worker).await;

        sleep(Duration::from_secs(5)).await;
        assert_eq!(rounds.started(), 1);
        assert!(!is_stopped("stopped-after-a-panic"));
    });
}

// abort() in the pause: it goes on, and it counts once
#[test]
fn abort_in_the_pause_changes_nothing() {
    run(async {
        let (worker, rounds) = start("aborted-in-the-pause");
        sleep(ROUND / 2).await;
        worker.abort();
        sleep(ROUND).await;
        for _ in 0..3 {
            worker.abort();
        }

        // The pause ends 900 ms later. Then come one round and half of the next one.
        sleep(Duration::from_secs(1) + ROUND / 2).await;
        assert_eq!(rounds.started(), 3);
        assert!(!is_stopped("aborted-in-the-pause"), "1 restart");
        worker.stop().await;
    });
}

// abort() ends the round too, and it gives back what it owns
#[test]
fn aborted_round_ends() {
    let (running, ended) = (Arc::new(()), Rounds::default());
    let (owned, counter) = (running.clone(), ended.clone());

    run(async move {
        let worker = supervise("is-aborted", move || {
            let (owned, ended) = (owned.clone(), counter.clone());
            async move {
                // As a subscriber does it: the message ends with its round.
                let message = async move {
                    sleep(Duration::from_secs(3)).await;
                    ended.next();
                    drop(owned);
                    Ok(())
                };
                guarded(message).await.expect("the message is fine");
            }
        });
        // The test and the worker hold one each, a running round one more.
        sleep(ROUND).await;
        assert_eq!(Arc::strong_count(&running), 3, "one round runs");

        worker.abort();
        sleep(ROUND).await;
        assert_eq!(Arc::strong_count(&running), 2, "the round goes on");

        sleep(Duration::from_secs(3)).await;
        assert_eq!(Arc::strong_count(&running), 3, "one new round runs");
        assert_eq!(ended.started(), 0, "the old round reached its end");
        worker.stop().await;
    });
}

// a round that cannot be interrupted holds the next one back, also longer than 1 s
#[test]
fn rounds_of_one_worker_never_overlap() {
    let _lock = free(&LOG_LOCK);
    let rounds = Rounds::default();
    let counter = rounds.clone();
    let (release, wait) = mpsc::channel::<()>();
    let wait = Arc::new(Mutex::new(wait));
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_time()
        .build()
        .expect("the runtime starts");

    // The real clock: the first round blocks its thread, so a paused clock would stand still.
    let test = async move {
        let worker = supervise("blocks-its-thread", move || {
            let (number, wait) = (counter.next(), wait.clone());
            async move {
                if number == 1 {
                    let _released = free(&wait).recv_timeout(Duration::from_secs(5));
                }
                sleep(ROUND).await;
            }
        });
        wait_for(&rounds, 1).await;
        worker.abort();
        sleep(Duration::from_millis(1200)).await;
        assert_eq!(rounds.started(), 1, "two rounds overlap");

        release.send(()).expect("the first round waits");
        wait_for(&rounds, 2).await;
        worker.stop().await;
    };
    let result = runtime.block_on(async { timeout(Duration::from_secs(20), test).await });
    runtime.shutdown_background();
    result.expect("the test ends");
}

// nor do their messages: work in guarded() that blocks goes on after its round was aborted
#[test]
fn message_that_blocks_holds_the_next_round_back() {
    run_on_threads(|_| async {
        let (open, gate) = Gate::new();
        let messages = gate.messages.clone();
        let worker = supervise("aborted-with-a-message", move || {
            let gate = gate.clone();
            async move {
                let message = async move {
                    gate.block();
                    Ok(())
                };
                guarded(message).await.expect("the message is fine");
                sleep(ROUND).await;
            }
        });
        wait_for(&messages, 1).await;
        worker.abort();
        sleep(Duration::from_millis(1100)).await;
        assert_eq!(messages.started(), 1, "two messages overlap");

        // stop() returns, so the worker noticed the end of the message.
        drop(open);
        worker.stop().await;
    });
}

// a round owns what it uses, so a panic gives it back
#[test]
fn every_round_has_its_own_task() {
    let tasks = Arc::new(Mutex::new(Vec::new()));
    let shared = tasks.clone();

    run(async move {
        let worker = supervise("many-tasks", move || {
            let tasks = shared.clone();
            async move {
                free(&tasks).push(tokio::task::id());
                sleep(ROUND).await;
            }
        });
        sleep(ROUND * 2 + ROUND / 2).await;
        worker.stop().await;
    });

    let tasks = free(&tasks);
    assert_eq!(tasks.len(), 3);
    let different: HashSet<_> = tasks.iter().collect();
    assert_eq!(different.len(), 3, "{tasks:?}");
}

/// Stops a worker that waits and checks that no time passes.
async fn stop_at_once(worker: &Worker) {
    let start = Instant::now();
    let stopped = timeout(ROUND, worker.stop()).await;
    let at_once = start.elapsed() < Duration::from_millis(10);
    assert!(stopped.is_ok() && at_once, "stop() waits");
}
