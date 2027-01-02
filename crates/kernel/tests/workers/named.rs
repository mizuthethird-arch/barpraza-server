//! The workers that `Workers::stopped()` names.

use std::time::Duration;

use kernel::workers::{guarded, supervise};
use tokio::time::{Instant, sleep, timeout};

use super::tools::{
    Gate, ROUND, Rounds, SECRET, is_stopped, run, run_on_threads, start, wait_for, wait_until,
};

// in Workers::stopped()
#[test]
fn stopped_worker_is_named() {
    run(async {
        let (worker, _) = start("is-named");
        let (other, _) = start("goes-on");
        sleep(ROUND / 2).await;
        assert!(!is_stopped("is-named"), "it runs");

        worker.abort();
        sleep(Duration::from_millis(10)).await;
        assert!(is_stopped("is-named"), "it does not run");
        assert!(!is_stopped("goes-on"), "the other one runs");

        sleep(Duration::from_secs(1)).await;
        assert!(!is_stopped("is-named"), "it runs again");
        worker.stop().await;
        other.stop().await;
    });
}

// more than 3 times in a minute
#[test]
fn worker_that_starts_again_too_often_is_named() {
    run(async {
        let name = "starts-too-often";
        let (worker, _) = start(name);
        sleep(ROUND / 2).await;
        // One start again every 10 s: after 10, 20, 30 and 40 s.
        for restarts in 1..=4 {
            sleep(Duration::from_secs(9)).await;
            worker.abort();
            sleep(Duration::from_millis(1050)).await;
            assert_eq!(is_stopped(name), restarts > 3, "{restarts} restarts");
        }

        // The first one is a minute old at 70 s.
        sleep(Duration::from_secs(28)).await;
        assert!(is_stopped(name), "68 s: 4 in the last minute");
        sleep(Duration::from_secs(4)).await;
        assert!(!is_stopped(name), "72 s: 3 in the last minute");
        worker.stop().await;
    });
}

// a restart counts from the start of the new round, and not from the end of the old one
#[test]
fn restart_counts_from_the_start_of_the_new_round() {
    run(async {
        let name = "starts-again-at-the-second";
        // Long rounds, so that no round ends in the moment of an `abort()`.
        let worker = supervise(name, || sleep(Duration::from_secs(90)));
        sleep(ROUND).await;
        let first_end = Instant::now();
        for _ in 0..4 {
            worker.abort();
            sleep(Duration::from_millis(1100)).await;
        }

        // The first restart came 1 s after the first end, so it is a minute old at 61 s.
        sleep(Duration::from_millis(60_500) - first_end.elapsed()).await;
        assert!(is_stopped(name), "60.5 s: 4 in the last minute");
        sleep(Duration::from_millis(600)).await;
        assert!(!is_stopped(name), "61.1 s: 3 in the last minute");
        worker.stop().await;
    });
}

// each worker is one of its own, also with the name of another one
#[test]
fn two_workers_with_one_name_are_two() {
    run(async {
        let (first, _) = start("twins");
        let (second, _) = start("twins");
        sleep(ROUND / 2).await;
        assert!(!is_stopped("twins"), "both run");

        first.abort();
        sleep(Duration::from_millis(10)).await;
        assert!(is_stopped("twins"), "the first one does not run");
        second.stop().await;
        assert!(is_stopped("twins"), "only the second one left the list");

        sleep(Duration::from_secs(1)).await;
        assert!(!is_stopped("twins"), "the first one runs again");
        first.stop().await;
    });
}

// in the pause after a panic too
#[test]
fn worker_in_the_pause_after_a_panic_is_named() {
    run(async {
        let name = "pauses-after-a-panic";
        let worker = supervise(name, || async {
            sleep(ROUND).await;
            panic!("{SECRET}");
        });
        sleep(ROUND / 2).await;
        assert!(!is_stopped(name), "the first round runs");

        // The pause is from 100 ms to 1100 ms.
        sleep(Duration::from_millis(60)).await;
        assert!(is_stopped(name), "110 ms: the pause has begun");
        sleep(Duration::from_millis(980)).await;
        assert!(is_stopped(name), "1090 ms: the pause goes on");
        sleep(Duration::from_millis(20)).await;
        assert!(!is_stopped(name), "1110 ms: the second round runs");

        // stop() waits for a round that panics, but for no pause after it.
        let start = Instant::now();
        worker.stop().await;
        assert!(start.elapsed() < ROUND, "stop() waits for the pause");
        assert_eq!(worker.panics(), 2);
        sleep(Duration::from_secs(5)).await;
        assert_eq!(worker.panics(), 2, "a round follows");
        assert!(!is_stopped(name), "it should not run");
    });
}

// a start after a panic counts like a start after an end
#[test]
fn worker_that_panics_too_often_is_named() {
    let rounds = Rounds::default();
    let counter = rounds.clone();

    run(async move {
        let name = "panics-too-often";
        let worker = supervise(name, move || {
            let number = counter.next();
            async move {
                if number <= 4 {
                    sleep(Duration::from_secs(9)).await;
                    panic!("{SECRET}");
                }
                sleep(ROUND).await;
            }
        });
        // One start again every 10 s: after 10, 20, 30 and 40 s.
        sleep(Duration::from_millis(50)).await;
        for restarts in 1..=4 {
            sleep(Duration::from_secs(10)).await;
            assert_eq!(rounds.started(), restarts + 1, "a round runs");
            assert_eq!(is_stopped(name), restarts > 3, "{restarts} restarts");
        }

        // The first one is a minute old at 70 s.
        sleep(Duration::from_secs(28)).await;
        assert!(is_stopped(name), "68 s: 4 in the last minute");
        sleep(Duration::from_secs(4)).await;
        assert!(!is_stopped(name), "72 s: 3 in the last minute");
        worker.stop().await;
    });
}

// two starts after a panic and two after an end are four
#[test]
fn starts_after_panics_and_ends_count_together() {
    let rounds = Rounds::default();
    let counter = rounds.clone();

    run(async move {
        let name = "panics-and-ends";
        let worker = supervise(name, move || {
            let number = counter.next();
            async move {
                sleep(ROUND).await;
                assert!(number > 2, "{SECRET}");
            }
        });
        // Two rounds that panic, a pause after each, and half of the third round.
        sleep(Duration::from_secs(2) + ROUND * 2 + ROUND / 2).await;
        assert_eq!(worker.panics(), 2);
        assert!(!is_stopped(name), "2 restarts");

        for restarts in 3..=4 {
            worker.abort();
            sleep(Duration::from_secs(1) + ROUND / 2).await;
            assert_eq!(rounds.started(), restarts + 1, "a round runs");
            assert_eq!(is_stopped(name), restarts > 3, "{restarts} restarts");
        }
        worker.stop().await;
    });
}

// it left the list, so its old restarts do not count
#[test]
fn stopped_worker_is_not_named_for_its_restarts() {
    run(async {
        let name = "stopped-after-restarts";
        let (worker, _) = start(name);
        sleep(ROUND / 2).await;
        for _ in 0..4 {
            worker.abort();
            sleep(Duration::from_secs(1) + ROUND / 2).await;
        }
        assert!(is_stopped(name), "4 restarts");

        worker.stop().await;
        assert!(!is_stopped(name), "it should not run");
    });
}

// the task that starts the rounds is gone, here with its runtime, and nobody called stop()
#[test]
fn worker_whose_supervisor_died_is_named() {
    let name = "has-no-supervisor";
    run(async {
        let _worker = start(name);
        sleep(ROUND / 2).await;
        assert!(!is_stopped(name), "it runs");
    });
    assert!(is_stopped(name), "no round will ever follow");
}

// at once, and until the message has ended, also when that takes longer than the pause
#[test]
fn panic_of_a_round_counts_while_its_message_blocks() {
    run_on_threads(|_| async {
        let name = "panics-before-its-message";
        let (open, gate) = Gate::new();
        let messages = gate.messages.clone();
        let worker = supervise(name, move || {
            let gate = gate.clone();
            async move {
                let message = async move {
                    gate.block();
                    Ok(())
                };
                let _given_up = timeout(ROUND * 2, guarded(message)).await;
                panic!("{SECRET}");
            }
        });
        wait_for(&messages, 1).await;
        wait_until(|| worker.panics() == 1 && is_stopped(name)).await;
        assert_eq!(worker.panics(), 1, "the panic counts at once");
        assert!(is_stopped(name), "the round has ended");

        sleep(Duration::from_millis(1100)).await;
        assert_eq!(messages.started(), 1, "two rounds overlap");
        assert_eq!(worker.panics(), 1, "it counts once");
        assert!(is_stopped(name), "it still waits for the message");
        drop(open);
        worker.stop().await;
    });
}

// the same for a round that was aborted
#[test]
fn aborted_worker_is_named_while_its_message_blocks() {
    run_on_threads(|_| async {
        let name = "aborted-before-its-message";
        let (open, gate) = Gate::new();
        let messages = gate.messages.clone();
        let worker = supervise(name, move || {
            let gate = gate.clone();
            async move {
                let message = async move {
                    gate.block();
                    Ok(())
                };
                guarded(message).await.expect("the message is fine");
            }
        });
        wait_for(&messages, 1).await;
        assert!(!is_stopped(name), "it runs");
        worker.abort();
        wait_until(|| is_stopped(name)).await;
        assert!(is_stopped(name), "the round has ended");
        drop(open);
        worker.stop().await;
    });
}
