//! Sends requests to a router and keeps its log.

use std::io;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use axum::Router;
use axum::body::{Body, to_bytes};
use axum::extract::Request;
use axum::http::HeaderMap;
use kernel::logging::create_logger;
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tower::ServiceExt;
use tracing::dispatcher;

/// Held while a test runs. Without it a test that listens to no log can make tracing switch off
/// the log line for a test that listens at the same moment.
static LOG_LOCK: Mutex<()> = Mutex::new(());

/// Runs a test with a log of its own and gives the lines. `level` is a value of LOG_LEVEL.
pub fn run(level: &str, test: impl Future<Output = ()>) -> Vec<Value> {
    run_within(Duration::from_secs(60), level, test)
}

/// As `run`, with a limit of its own: a test that pauses the clock can pass a minute in no time.
pub fn run_within(limit: Duration, level: &str, test: impl Future<Output = ()>) -> Vec<Value> {
    let _lock = LOG_LOCK.lock().unwrap_or_else(PoisonError::into_inner);
    let log = Log::default();
    let writer = log.clone();
    let logger = create_logger(level, move || writer.clone());
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("the runtime starts");

    let limited = async { tokio::time::timeout(limit, test).await };
    let result = dispatcher::with_default(&logger, || runtime.block_on(limited));
    result.expect("the test ends");

    let bytes = log.0.lock().unwrap_or_else(PoisonError::into_inner);
    let text = String::from_utf8_lossy(&bytes);
    text.lines()
        .map(|line| serde_json::from_str(line).expect("every line is JSON"))
        .collect()
}

pub struct Answer {
    pub status: u16,
    pub headers: HeaderMap,
    pub text: String,
}

impl Answer {
    pub fn json(&self) -> Value {
        serde_json::from_str(&self.text).unwrap_or(Value::Null)
    }
}

pub async fn send(app: &Router, request: Request) -> Answer {
    let response = app.clone().oneshot(request).await;
    let response = response.expect("the router answers");
    let status = response.status().as_u16();
    let headers = response.headers().clone();
    let bytes = to_bytes(response.into_body(), usize::MAX).await;
    let bytes = bytes.expect("the answer is read");
    Answer {
        status,
        headers,
        text: String::from_utf8(bytes.to_vec()).expect("the answer is UTF-8"),
    }
}

/// A request without a body.
pub fn bare(method: &str, path: &str) -> Request {
    Request::builder()
        .method(method)
        .uri(path)
        .body(Body::empty())
        .expect("the request is valid")
}

pub fn error(code: &str, message: &str) -> Value {
    json!({ "error": { "code": code, "message": message } })
}

/// A real server for this router. It ends with the runtime of the test.
pub async fn serve(app: Router) -> SocketAddr {
    let listener = TcpListener::bind("127.0.0.1:0").await;
    let listener = listener.expect("a port is free");
    let address = listener.local_addr().expect("the server has an address");
    let service = app.into_make_service_with_connect_info::<SocketAddr>();
    tokio::spawn(async { axum::serve(listener, service).await });
    address
}

/// Sends these bytes and gives the whole answer. The request must say `Connection: close`.
pub async fn ask(address: SocketAddr, request: &[u8]) -> String {
    let mut caller = TcpStream::connect(address).await.expect("it listens");
    let (mut reads, mut writes) = caller.split();
    // The server may answer before it has read everything.
    let _ = writes.write_all(request).await;
    let mut answer = Vec::new();
    let _ = reads.read_to_end(&mut answer).await;
    String::from_utf8(answer).expect("the answer is UTF-8")
}

#[derive(Clone, Default)]
struct Log(Arc<Mutex<Vec<u8>>>);

impl io::Write for Log {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let mut log = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        log.extend(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}
