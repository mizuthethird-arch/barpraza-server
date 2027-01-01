//! Real requests over TCP to a server with several threads and one logger for the whole process.
//!
//! All tests share the server and its log. Each one reads only the lines of its own request ids.

use std::future::pending;
use std::io::{self, Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::sync::{LazyLock, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::Duration;

use axum::routing::get;
use axum::{Router, middleware};
use kernel::logging::{create_logger, request_log};
use serde_json::Value;
use tokio::net::TcpListener;
use tokio::runtime::Runtime;

static LOG: Mutex<Vec<u8>> = Mutex::new(Vec::new());
static SERVER: LazyLock<Server> = LazyLock::new(start_server);

// the whole way of a request with a secret in its path, query and header
#[test]
fn a_real_request_gets_its_id_and_leaves_one_line_without_secrets() {
    let id = "00000000-0000-4000-8000-000000000001";
    let path = "/qr/leak-path?token=leak-query&lang=gl";

    let answer = read_answer(ask(path, id, "Authorization: Bearer leak-header\r\n"));

    assert!(answer.starts_with("HTTP/1.1 200 OK\r\n"), "{answer}");
    assert_id(&answer, id);
    assert!(
        answer.contains("x-content-type-options: nosniff\r\n"),
        "{answer}"
    );
    assert!(answer.ends_with("\r\n\r\nhello"), "{answer}");
    let line = &lines_of(id, 1)[0];
    assert_eq!(line["msg"], "request completed");
    assert_eq!(
        line["req"]["url"],
        "/qr/[REDACTED]?token=[REDACTED]&lang=gl"
    );
    assert_eq!(line["req"]["headers"]["authorization"], "[REDACTED]");
    assert_eq!(line["res"]["statusCode"], 200);
    assert!(!line.to_string().contains("leak-"), "{line}");
}

// the caller hangs up while the route works
#[test]
fn a_caller_that_hangs_up_leaves_the_line_request_aborted() {
    let id = "00000000-0000-4000-8000-000000000002";

    let caller = ask("/hangs", id, "");
    assert_eq!(lines_of(id, 1)[0]["msg"], "the route works");
    drop(caller);

    let line = &lines_of(id, 2)[1];
    assert_eq!(line["msg"], "request aborted");
    assert_eq!(line["req"]["url"], "/hangs");
    assert_eq!(line.get("res"), None);
}

// the caller gets no answer, the log has its line, and the server goes on
#[test]
fn a_panic_leaves_a_line_and_the_server_goes_on() {
    let id = "00000000-0000-4000-8000-000000000003";
    let next_id = "00000000-0000-4000-8000-000000000004";

    assert_eq!(read_answer(ask("/panics", id, "")), "");

    let line = &lines_of(id, 1)[0];
    assert_eq!(line["msg"], "request errored");
    assert!(line["err"]["message"].is_string(), "{line}");
    assert!(!line.to_string().contains("leak-"), "{line}");

    let answer = read_answer(ask("/qr/x", next_id, ""));
    assert!(answer.starts_with("HTTP/1.1 200 OK\r\n"), "{answer}");
    assert_eq!(lines_of(next_id, 1)[0]["msg"], "request completed");
}

// the threads of the server write at the same time
#[test]
fn requests_at_the_same_time_keep_their_own_lines() {
    let ids: Vec<String> = (100..130)
        .map(|number| format!("00000000-0000-4000-8000-000000000{number}"))
        .collect();

    // Every request is sent before the first answer is read.
    let callers: Vec<TcpStream> = ids
        .iter()
        .map(|id| ask(&format!("/slow?caller={id}"), id, ""))
        .collect();
    for (caller, id) in callers.into_iter().zip(&ids) {
        assert_id(&read_answer(caller), id);
    }

    for id in &ids {
        let lines = lines_of(id, 2);
        assert_eq!(lines[0]["msg"], "the route works");
        assert_eq!(lines[1]["msg"], "request completed");
        for line in lines {
            assert_eq!(line["req"]["query"]["caller"], id.as_str());
        }
    }
}

struct Server {
    address: SocketAddr,
    /// The server lives as long as its threads.
    _threads: Runtime,
}

fn start_server() -> Server {
    let logger = create_logger("info", || LogWriter);
    tracing::dispatcher::set_global_default(logger).expect("there is no other logger");

    let threads = Runtime::new().expect("the threads start");
    let listener = threads
        .block_on(TcpListener::bind("127.0.0.1:0"))
        .expect("a port is free");
    let address = listener.local_addr().expect("the server has an address");
    threads.spawn(async { axum::serve(listener, app()).await });
    Server {
        address,
        _threads: threads,
    }
}

fn app() -> Router {
    Router::new()
        .route("/qr/{token}", get(|| async { "hello" }))
        .route("/hangs", get(hangs))
        .route("/slow", get(is_slow))
        .route("/panics", get(panics))
        .layer(middleware::from_fn(request_log))
}

async fn hangs() {
    tracing::info!("the route works");
    pending().await
}

async fn is_slow() {
    tokio::time::sleep(Duration::from_millis(50)).await;
    tracing::info!("the route works");
}

async fn panics() {
    panic!("GET /qr/leak-panic failed");
}

/// Sends a request. `more` is empty or whole header lines.
fn ask(path: &str, id: &str, more: &str) -> TcpStream {
    let mut caller = TcpStream::connect(SERVER.address).expect("the server listens");
    let request = format!(
        "GET {path} HTTP/1.1\r\nHost: bar\r\nConnection: close\r\nX-Request-Id: {id}\r\n{more}\r\n"
    );
    let sent = caller.write_all(request.as_bytes());
    sent.expect("the request is sent");
    caller
}

/// Everything until the server closes the connection.
fn read_answer(mut caller: TcpStream) -> String {
    let limit = Some(Duration::from_secs(10));
    caller.set_read_timeout(limit).expect("the limit is valid");
    let mut answer = String::new();
    let read = caller.read_to_string(&mut answer);
    read.expect("the server answers and closes the connection");
    answer
}

fn assert_id(answer: &str, id: &str) {
    let header = format!("x-request-id: {id}\r\n");
    assert!(answer.contains(&header), "no {id} in {answer}");
}

/// The lines of a request, as soon as there are `count`.
fn lines_of(id: &str, count: usize) -> Vec<Value> {
    for _ in 0..500 {
        let lines = log_of(id);
        if lines.len() >= count {
            assert_eq!(lines.len(), count, "{lines:?}");
            return lines;
        }
        thread::sleep(Duration::from_millis(10));
    }
    panic!("{count} lines of {id} are missing: {:?}", log_of(id));
}

fn log_of(id: &str) -> Vec<Value> {
    let text = String::from_utf8(log().clone()).expect("the log is UTF-8");
    text.lines()
        .map(|line| serde_json::from_str(line).expect("every line is JSON"))
        .filter(|line: &Value| line["req"]["id"] == id)
        .collect()
}

/// The lock also after a test that failed while it held it.
fn log() -> MutexGuard<'static, Vec<u8>> {
    LOG.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Writes to the log that all tests share.
struct LogWriter;

impl Write for LogWriter {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        log().extend(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}
