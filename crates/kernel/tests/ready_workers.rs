//! `/readyz` and the workers that do not run. The list of the workers belongs to the whole process,
//! so the tests here have a program of their own. `run` lets only one test run at a time, and each
//! stops its workers before it checks anything: one that is left behind would be named in the next
//! test.

#[allow(dead_code)] // Each test program uses only a part of these.
mod http_tools;

use std::time::Duration;

use axum::Router;
use http_tools::{bare, run, send};
use kernel::http::{ServiceOptions, create_service};
use kernel::workers::{Worker, Workers, supervise};
use serde_json::Value;
use tokio::time::sleep;

fn service() -> Router {
    create_service(ServiceOptions::new(|| async { true }), Router::new())
}

/// A worker with long rounds: `stop()` waits for the one in progress.
fn worker(name: &str) -> Worker {
    supervise(name, || sleep(Duration::from_secs(10)))
}

/// Long enough for a round to begin or to end. The clock is paused, so nobody waits for it.
async fn a_moment() {
    sleep(Duration::from_millis(10)).await;
}

/// The pause of a worker before it starts again, and a little more.
async fn the_pause() {
    sleep(Duration::from_millis(1100)).await;
}

/// The status and the body of a path.
async fn get(app: &Router, path: &str) -> (u16, String) {
    let answer = send(app, bare("GET", path)).await;
    (answer.status, answer.text)
}

fn ok() -> (u16, String) {
    (200, r#"{"status":"ok"}"#.to_string())
}

// the caller reads no name, and the server itself is well
#[test]
fn readyz_is_unavailable_while_a_worker_does_not_run() {
    run("silent", async {
        tokio::time::pause();
        let app = service();
        let workers = [worker("relay.venue"), worker("consumer.orders")];
        a_moment().await;
        let before = get(&app, "/readyz").await;

        workers[1].abort();
        a_moment().await;
        let (ready, health) = (get(&app, "/readyz").await, get(&app, "/healthz").await);

        the_pause().await;
        let after = get(&app, "/readyz").await;
        for worker in &workers {
            worker.stop().await;
        }
        let stopped = get(&app, "/readyz").await;

        assert_eq!(before, ok(), "all run");
        let unavailable = r#"{"status":"unavailable"}"#.to_string();
        assert_eq!(ready, (503, unavailable), "one does not run");
        assert_eq!(health, ok(), "/healthz while one does not run");
        assert_eq!(after, ok(), "it runs again");
        assert_eq!(stopped, ok(), "they ended because they should");
    });
}

// the database is asked first, and its failure is answer enough
#[test]
fn readyz_with_a_dead_database_does_not_ask_the_workers() {
    let lines = run("info", async {
        tokio::time::pause();
        let app = create_service(ServiceOptions::new(|| async { false }), Router::new());
        let worker = worker("relay.orders");
        a_moment().await;
        worker.abort();
        a_moment().await;
        let (stopped, ready) = (Workers::stopped(), get(&app, "/readyz").await);
        worker.stop().await;

        assert_eq!(stopped, ["relay.orders"]);
        let unavailable = r#"{"status":"unavailable"}"#.to_string();
        assert_eq!(ready, (503, unavailable));
    });
    let is_asked = |line: &Value| line["msg"] == "workers are stopped";
    assert!(!lines.iter().any(is_asked), "{lines:#?}");
}

// Docker asks every few seconds: one line for each change, and not one for each question. When no
// worker is stopped any more, the line has no name
#[test]
fn log_names_the_stopped_workers_once_for_each_change() {
    let names = ["relay.stock", "consumer.stock"];
    let lines = run("info", async {
        tokio::time::pause();
        let app = service();
        let [relay, consumer] = names.map(worker);
        let ask_often = async |times: u32| {
            a_moment().await;
            for _ in 0..times {
                get(&app, "/readyz").await;
            }
        };
        ask_often(3).await;
        relay.abort();
        ask_often(3).await;
        consumer.abort();
        ask_often(3).await;
        // Both run again, and then the same two stop a second time.
        the_pause().await;
        ask_often(3).await;
        relay.abort();
        consumer.abort();
        ask_often(3).await;
        relay.stop().await;
        consumer.stop().await;
        ask_often(3).await;
    });

    // The level of each line that is not about a request, and the names in it.
    let changes: Vec<(u64, Vec<&str>)> = lines
        .iter()
        .filter(|line| line["res"].is_null())
        .map(|line| {
            let text = line.to_string();
            let is_in = |name: &&str| text.contains(*name);
            let names = names.into_iter().filter(is_in).collect();
            (line["level"].as_u64().unwrap_or_default(), names)
        })
        .collect();
    let named: Vec<&[&str]> = changes.iter().map(|(_, names)| &names[..]).collect();
    let (one, both, none) = (&names[..1], &names[..], &[][..]);
    assert_eq!(named, [one, both, none, both, none], "{lines:#?}");
    for (level, names) in &changes {
        assert_eq!(*level == 30, names.is_empty(), "{lines:#?}");
    }
}
