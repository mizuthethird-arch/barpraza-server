//! A request that changes something runs to its end, also when its caller hangs up. The second call
//! with the same key of `idempotent` belongs to T024, which builds that function. What it needs is
//! held here: the work of the first call is saved although its caller has left.

#[allow(dead_code)] // Each test program uses only a part of these.
mod common;
#[allow(dead_code)]
mod http_tools;
#[allow(dead_code)]
#[path = "telemetry/memory.rs"]
mod memory;

use std::net::SocketAddr;
use std::path::Path;
use std::pin::pin;
use std::process::Command;
use std::sync::{Arc, Mutex};
use std::task::Poll;
use std::time::Duration;

use axum::http::{Extensions, Method, StatusCode};
use axum::response::Response;
use axum::routing::{any, post};
use axum::{Extension, Json, Router};
use common::{database, texts};
use http_tools::{ask, bare, send, serve};
use kernel::db::{create_pool, with_transaction};
use kernel::error::{AppError, ErrorCode};
use kernel::http::{JsonBody, RunningRequests, ServiceOptions, client_ip, create_service};
use kernel::logging::RequestId;
use kernel::messaging::outbox::create_outbox;
use kernel::migrate::run_migrations;
use kernel::workers::lock;
use memory::{sent_by, with_log};
use serde_json::{Value, json};
use tokio::io::AsyncWriteExt;
use tokio::net::TcpStream;
use tokio::time::{Instant, sleep, timeout};

const SECRET: &str = "leak-me";
const SECOND_PROCESS: &str = "RUN_TO_END_TEST_SECOND_PROCESS";
const REQUEST_ID: &str = "3f0c8a3e-6a0b-4a52-9d57-0b5d2f6f9c11";
const TRACE: &str = "4bf92f3577b34da6a3ce929d0e0e4736";
/// How long the work of a route takes.
const WORK: Duration = Duration::from_millis(300);
/// Far less than `WORK`.
const AT_ONCE: Duration = Duration::from_millis(50);

/// What the routes did, in its order.
#[derive(Clone, Default)]
struct Notes(Arc<Mutex<Vec<String>>>);

impl Notes {
    fn add(&self, text: &str) {
        lock(&self.0).push(text.to_string());
    }

    /// The notes that start with this word.
    fn of(&self, word: &str) -> Vec<String> {
        let mut notes = lock(&self.0).clone();
        notes.retain(|note| note.starts_with(word));
        notes.sort();
        notes
    }

    async fn wait_for(&self, word: &str, number: usize) {
        let started = Instant::now();
        while self.of(word).len() < number {
            assert!(started.elapsed() < Duration::from_secs(5), "{word}");
            sleep(Duration::from_millis(5)).await;
        }
    }

    /// A route that works for a while and then saves, for every method.
    fn routes(&self) -> Router {
        let notes = self.clone();
        let work = async move |method: Method| {
            notes.add(&format!("began {method}"));
            sleep(WORK).await;
            tracing::info!("the work is saved");
            notes.add(&format!("saved {method}"));
        };
        Router::new().route("/work", any(work))
    }
}

fn service(running: &RunningRequests, routes: Router) -> Router {
    let options = ServiceOptions::new(|| async { true });
    create_service(options.running_requests(running.clone()), routes)
}

fn request(method: &str, path: &str, more: &str) -> String {
    format!("{method} {path} HTTP/1.1\r\nHost: bar\r\nConnection: close\r\n{more}\r\n")
}

/// Sends these bytes and keeps the connection. The caller hangs up when it is dropped.
async fn call(address: SocketAddr, request: &str) -> TcpStream {
    let mut caller = TcpStream::connect(address).await.expect("it listens");
    let sent = caller.write_all(request.as_bytes()).await;
    sent.expect("the server reads");
    caller
}

// the counter knows them until they have ended, and the log has their request id
#[test]
fn work_that_changes_something_goes_on_when_the_caller_leaves() {
    let lines = with_log("info", async || {
        let (notes, running) = (Notes::default(), RunningRequests::new());
        let address = serve(service(&running, notes.routes())).await;
        let mut callers = Vec::new();
        for method in ["POST", "PUT", "PATCH", "DELETE", "OPTIONS", "GET", "HEAD"] {
            let id = format!("X-Request-Id: {REQUEST_ID}\r\n");
            callers.push(call(address, &request(method, "/work", &id)).await);
        }
        notes.wait_for("began", 7).await;
        drop(callers);

        let waiting = timeout(WORK * 10, running.wait_until_idle()).await;
        assert!(waiting.is_ok(), "it waits for nothing");
        let expected = [
            "saved DELETE",
            "saved OPTIONS",
            "saved PATCH",
            "saved POST",
            "saved PUT",
        ];
        assert_eq!(notes.of("saved"), expected);
        // Nobody waits for a GET, and its work was dropped.
        sleep(WORK * 2).await;
        assert_eq!(notes.of("saved"), expected);
    });

    let count = |msg: &str| lines.iter().filter(|line| line["msg"] == msg).count();
    assert_eq!(count("request aborted"), 7, "{lines:#?}");
    assert_eq!(count("the work is saved"), 5, "{lines:#?}");
    for line in &lines {
        assert_eq!(line["req"]["id"], REQUEST_ID, "{line}");
    }
}

// it counts from the first moment: the task of the work has not had its turn yet
#[test]
fn work_counts_also_when_the_caller_leaves_before_it_begins() {
    with_log("info", async || {
        let (notes, running) = (Notes::default(), RunningRequests::new());
        let app = service(&running, notes.routes());
        {
            let mut call = pin!(send(&app, bare("POST", "/work")));
            std::future::poll_fn(|context| {
                assert!(
                    call.as_mut().poll(context).is_pending(),
                    "the work takes time"
                );
                Poll::Ready(())
            })
            .await;
        }
        running.wait_until_idle().await;
        assert_eq!(notes.of(""), ["began POST", "saved POST"]);
    });
}

// status, headers and body of every kind of answer, and the work sees the whole request
#[test]
fn caller_that_stays_gets_the_answer_of_the_route() {
    with_log("info", async || {
        let echo = async |id: Extension<RequestId>, more: Extensions, body: JsonBody<Value>| {
            let ip = client_ip(&more).map(|ip| ip.to_string());
            let answer = json!({ "id": id.0.0, "ip": ip, "body": body.0 });
            (StatusCode::CREATED, [("x-own", "yes")], Json(answer))
        };
        let refused = async || AppError::new(ErrorCode::SplitOpen, "Still open");
        let odd = async || -> Response { panic!("{SECRET}") };
        let routes = Router::new()
            .route("/echo", post(echo))
            .route("/refused", post(refused))
            .route("/empty", post(async || StatusCode::NO_CONTENT))
            .route("/odd", post(odd));
        let address = serve(service(&RunningRequests::new(), routes)).await;

        let echoed = json!({ "id": REQUEST_ID, "ip": "127.0.0.1", "body": { "a": "ü" } });
        let error = |code, text| http_tools::error(code, text).to_string();
        let mut faults = Vec::new();
        for (path, status, header, body) in [
            ("/echo", "201 Created", "x-own: yes", echoed.to_string()),
            (
                "/refused",
                "409 Conflict",
                "content-type: application/json",
                error("split_open", "Still open"),
            ),
            ("/empty", "204 No Content", "", String::new()),
            (
                "/missing",
                "404 Not Found",
                "",
                error("not_found", "Route not found"),
            ),
            (
                "/odd",
                "500 Internal Server Error",
                "content-type: application/json",
                error("internal", "Internal server error"),
            ),
        ] {
            let more = format!(
                "X-Request-Id: {REQUEST_ID}\r\nContent-Type: application/json\r\nContent-Length: 10\r\n"
            );
            let sent = request("POST", path, &more) + r#"{"a":"ü"}"#;
            let answer = ask(address, sent.as_bytes()).await;
            let (head, text) = answer.split_once("\r\n\r\n").unwrap_or((&answer, ""));
            let is_right = head.starts_with(&format!("HTTP/1.1 {status}\r\n"))
                && head.contains(header)
                && head.contains(&format!("x-request-id: {REQUEST_ID}"))
                && text == body;
            if !is_right {
                faults.push(format!("{path}, not {status} {header} {body}: {answer:?}"));
            }
        }
        assert!(faults.is_empty(), "\n{}", faults.join("\n"));
    });
}

// the answer, the log and stderr do not have it, and nobody waits for the request any more
#[test]
fn text_of_a_panic_is_nowhere() {
    if std::env::var_os(SECOND_PROCESS).is_none() {
        // The panic hook writes to the stderr of the process, so the test runs in a second one.
        let program = std::env::current_exe().expect("the test has a file");
        let output = Command::new(program)
            .args(["--exact", "text_of_a_panic_is_nowhere", "--nocapture"])
            .env(SECOND_PROCESS, "yes")
            .output()
            .expect("the second process runs");
        let text = String::from_utf8_lossy(&output.stderr);
        assert!(output.status.success(), "{text}");
        assert!(!text.contains(SECRET), "stderr: {text}");
        return;
    }

    let lines = with_log("info", async || {
        let running = RunningRequests::new();
        let odd = async || -> StatusCode {
            sleep(AT_ONCE).await;
            panic!("{SECRET}")
        };
        let app = service(&running, Router::new().route("/odd", post(odd)));
        let address = serve(app).await;
        let more = format!("X-Request-Id: {REQUEST_ID}\r\n");
        let answer = ask(address, request("POST", "/odd", &more).as_bytes()).await;
        assert!(answer.starts_with("HTTP/1.1 500 "), "no 500: {answer:?}");
        // In the order of a server whose caller leaves before the panic.
        drop(call(address, &request("POST", "/odd", &more)).await);
        sleep(AT_ONCE * 3).await;
        let idle = timeout(AT_ONCE, running.wait_until_idle()).await;
        assert!(idle.is_ok(), "a panic stays in the counter");
    });
    let log = json!(lines).to_string();
    assert!(!log.contains(SECRET), "the log has the text");
    // Instead it says where, for which request.
    let place = |line: &&Value| line["place"].to_string().contains("tests/run_to_end.rs:");
    let places: Vec<&Value> = lines.iter().filter(place).collect();
    assert_eq!(places.len(), 2, "{lines:#?}");
    for line in places {
        assert_eq!(line["req"]["id"], REQUEST_ID, "{line}");
    }
}

// the outbox reads the active span, and a subscriber goes on with the same trace
#[test]
fn event_of_a_route_has_the_trace_of_the_request_also_when_the_caller_has_left() {
    let sent = sent_by("info", async || {
        let db = database(file!(), "the trace of an event").await;
        let pool = create_pool(&db.config(2));
        let migrations = concat!(env!("CARGO_MANIFEST_DIR"), "/migrations");
        let migrated = run_migrations(&pool, Path::new(migrations)).await;
        migrated.expect("the migrations run");

        let (notes, running) = (Notes::default(), RunningRequests::new());
        let (begins, work) = (notes.clone(), pool.clone());
        let open = async move || {
            begins.add("began");
            sleep(WORK).await;
            with_transaction(&work, |tx| {
                Box::pin(async move {
                    let data = json!({
                        "venue_id": "bar-praza",
                        "accepting_orders": true,
                        "paused_until": null,
                        "reason": null,
                    });
                    let outbox = create_outbox("venue", "bar-praza");
                    outbox.enqueue(tx, "venue.status", &data).await
                })
            })
            .await?;
            tracing::info!("the work is saved");
            Ok::<_, AppError>(())
        };
        let app = service(&running, Router::new().route("/open", post(open)));
        let address = serve(app).await;
        let more = format!("traceparent: 00-{TRACE}-00f067aa0ba902b7-01\r\n");
        let request = request("POST", "/open", &more);
        let leaves = call(address, &request).await;
        notes.wait_for("began", 1).await;
        drop(leaves);
        let answer = ask(address, request.as_bytes()).await;
        assert!(answer.starts_with("HTTP/1.1 200 "), "{answer}");
        running.wait_until_idle().await;

        let query = "SELECT COALESCE(payload ->> '$.traceparent', 'none') FROM outbox";
        let traces = texts(&pool, query).await;
        assert_eq!(traces.len(), 2, "one event for each request: {traces:?}");
        for trace in &traces {
            assert!(trace.starts_with(&format!("00-{TRACE}-")), "{traces:?}");
        }
    });
    let saved = sent
        .lines
        .iter()
        .filter(|l| l["msg"] == "the work is saved");
    let traces: Vec<&Value> = saved.map(|line| &line["trace_id"]).collect();
    assert_eq!(traces, [TRACE, TRACE]);
}

// a caller that leaves in the middle of the body has asked for nothing yet
#[test]
fn body_is_read_before_the_work_starts() {
    with_log("info", async || {
        let (notes, running) = (Notes::default(), RunningRequests::new());
        let address = serve(service(&running, notes.routes())).await;
        let json = "Content-Type: application/json\r\nContent-Length: 2\r\n";
        let half = request("POST", "/work", json) + "{";
        let mut slow = call(address, &half).await;
        let leaves = call(address, &half).await;
        sleep(AT_ONCE).await;
        let idle = timeout(AT_ONCE, running.wait_until_idle()).await;
        assert!(idle.is_ok(), "a body on its way counts as work");
        drop(leaves);

        // The other half comes, and now the work runs.
        slow.write_all(b"}").await.expect("the server reads");
        notes.wait_for("began", 1).await;
        let idle = timeout(AT_ONCE, running.wait_until_idle()).await;
        assert!(idle.is_err(), "the work does not count");
        running.wait_until_idle().await;
        assert_eq!(notes.of(""), ["began POST", "saved POST"]);
    });
}

// each server waits for its own work, and every router of one server counts in the same place
#[test]
fn two_servers_do_not_count_each_other() {
    with_log("info", async || {
        let notes = Notes::default();
        let (busy, quiet) = (RunningRequests::new(), RunningRequests::new());
        let one = serve(service(&busy, notes.routes())).await;
        let two = serve(service(&busy, notes.routes())).await;
        let other = serve(service(&quiet, notes.routes())).await;
        ask(other, request("PUT", "/work", "").as_bytes()).await;

        let first = call(one, &request("POST", "/work", "")).await;
        sleep(WORK / 2).await;
        let second = call(two, &request("DELETE", "/work", "")).await;
        notes.wait_for("began", 3).await;
        drop((first, second));

        let idle = timeout(AT_ONCE, quiet.wait_until_idle()).await;
        assert!(idle.is_ok(), "it waits for the work of another server");
        busy.wait_until_idle().await;
        let expected = ["saved DELETE", "saved POST", "saved PUT"];
        assert_eq!(notes.of("saved"), expected);
        // Nothing runs, so it ends at once, each time.
        for running in [&busy, &quiet, &RunningRequests::new()] {
            let idle = timeout(AT_ONCE, running.wait_until_idle()).await;
            assert!(idle.is_ok(), "nothing runs");
        }
    });
}
