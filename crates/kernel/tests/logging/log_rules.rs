//! Rules of the log lines and of the request layer that the original suites do not check.

use std::collections::HashSet;
use std::future::pending;
use std::io;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::body::Body;
use axum::extract::{Path, Request};
use axum::http::{HeaderValue, StatusCode};
use axum::response::Response;
use axum::routing::get;
use axum::{Router, middleware};
use kernel::logging::{RequestId, request_log};
use serde_json::{Value, json};
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;
use tower::ServiceExt;

use crate::capture::{Output, block_on, log_of, log_to, send};
use crate::logging_trace::{SPAN_ID, TRACE_ID, in_active_span};

const UUID: &str = "2b2c0f56-6f67-4d5b-9d3b-6b3b0a0f6b11";

// the levels 10 to 50; tracing has no fatal
#[test]
fn a_line_has_the_number_of_its_level() {
    let output = Output::default();
    log_to("trace", output.clone(), log_one_line_per_level);

    let expected = [
        ("trace", 10),
        ("debug", 20),
        ("info", 30),
        ("warn", 40),
        ("error", 50),
    ];
    assert_eq!(output.lines().len(), expected.len(), "{}", output.text());
    for (level, number) in expected {
        assert_eq!(output.line(level)["level"], number, "level {level}");
    }
}

// LOG_LEVEL
#[test]
fn lines_below_the_level_are_not_written() {
    let rows = [
        ("silent", 0),
        ("fatal", 0),
        ("error", 1),
        ("warn", 2),
        ("info", 3),
        ("debug", 4),
        ("trace", 5),
    ];
    for (level, expected) in rows {
        let output = Output::default();
        log_to(level, output.clone(), log_one_line_per_level);
        assert_eq!(output.lines().len(), expected, "level {level}");
    }
}

// UTC with milliseconds, like the lines of the Node services
#[test]
fn a_line_has_its_time_in_utc() {
    // The line has no part of a millisecond, so the time before it has none either.
    let before = whole_milliseconds(OffsetDateTime::now_utc());
    let output = log_of(|| tracing::info!("now"));
    let after = OffsetDateTime::now_utc();

    let line = output.line("now");
    let text = line["time"].as_str().expect("the line has a time");
    assert_eq!(text.len(), "2026-12-31T23:59:59.000Z".len(), "{text}");
    assert!(text.ends_with('Z'), "{text}");
    let time = OffsetDateTime::parse(text, &Rfc3339).expect("the time is RFC 3339");
    assert!(before <= time && time <= after, "{before} {text} {after}");
}

// a field cannot forge the level or the time of its line
#[test]
fn a_field_does_not_replace_the_facts_of_a_line() {
    let output = log_of(|| tracing::info!(level = 99, time = "never", "real"));

    let line = output.line("real");
    assert_eq!(line["level"], 30);
    assert_ne!(line["time"], "never");
}

// numbers stay numbers; one that JSON does not know is null, and the line is still written
#[test]
fn a_number_is_written_as_a_number() {
    let output = log_of(|| {
        tracing::info!(
            below = -5,
            price = 2.5,
            largest = u64::MAX,
            unknown = f64::NAN,
            "numbers"
        );
    });

    let line = output.line("numbers");
    assert_eq!(line["below"], -5);
    assert_eq!(line["price"], 2.5);
    assert_eq!(line["largest"], u64::MAX);
    assert_eq!(line["unknown"], Value::Null);
}

// a line needs no message
#[test]
fn a_line_with_fields_only_is_written() {
    let output = log_of(|| tracing::info!(orderId = "o-1"));

    let lines = output.lines();
    assert_eq!(lines.len(), 1, "{}", output.text());
    assert_eq!(lines[0]["orderId"], "o-1");
}

// lines of several threads can only mix when a line is written in parts
#[test]
fn a_line_is_written_at_once_and_ends_with_its_only_line_break() {
    let (sender, writes) = mpsc::channel();
    log_to(
        "info",
        move || Parts(sender.clone()),
        || {
            tracing::info!("first\nline");
            tracing::info!("second");
        },
    );

    let writes: Vec<String> = writes.iter().collect();
    assert_eq!(writes.len(), 2, "{writes:?}");
    for write in writes {
        assert_eq!(write.find('\n'), Some(write.len() - 1), "{write:?}");
    }
}

// a UUID has 8-4-4-4-12 hexadecimal digits, in any case
#[test]
fn an_incoming_id_is_kept_only_in_the_form_of_a_uuid() {
    let kept = [UUID.to_string(), UUID.to_uppercase()];
    for id in kept {
        assert_eq!(id_of(&answer_with_id(&id)), id);
    }

    let replaced = [
        String::new(),
        UUID.replace('-', ""),
        format!("{{{UUID}}}"),
        format!("urn:uuid:{UUID}"),
        format!("{UUID}0"),
        format!("{UUID}, {UUID}"),
        UUID.replace('f', "g"),
        UUID.replacen('-', "0", 1),
        "2b2c0f566-f67-4d5b-9d3b-6b3b0a0f6b11".to_string(),
    ];
    for id in replaced {
        let answer = answer_with_id(&id);
        let new_id = id_of(&answer);
        assert_ne!(new_id, id, "id {id:?}");
        assert_eq!(new_id.len(), UUID.len(), "id {id:?} became {new_id}");
    }
}

// the id that the handler reads, in the extensions and in the header, is the one of answer and line
#[test]
fn the_handler_reads_the_id_of_the_answer_and_of_the_line() {
    let rows: [&[&str]; 4] = [&[], &["refused-1"], &[UUID], &["refused-1", "refused-2"]];
    for sent in rows {
        let mut request = get_request("/");
        for id in sent {
            let id = HeaderValue::from_static(id);
            request.headers_mut().append("x-request-id", id);
        }
        let seen = Arc::new(Mutex::new(None));
        let handler_ids = seen.clone();
        let handler = move |request: Request| async move {
            *handler_ids.lock().expect("the lock is free") = Some(ids_in(&request));
        };
        let app = Router::new()
            .route("/", get(handler))
            .layer(middleware::from_fn(request_log));

        let output = Output::default();
        let answer = log_to("info", output.clone(), || send(app, request));

        let id = id_of(&answer).to_string();
        let expected = (Some(id.clone()), vec![id.clone()]);
        let seen = seen.lock().expect("the lock is free").take();
        assert_eq!(seen, Some(expected), "sent {sent:?}");
        assert_eq!(output.line("request completed")["req"]["id"], id);
        assert!(!output.text().contains("refused"), "{}", output.text());
    }
}

// two requests never share a new id
#[test]
fn every_request_gets_its_own_id() {
    let ids: HashSet<String> = (0..20)
        .map(|_| id_of(&silent(get_request("/healthz"))).to_string())
        .collect();

    assert_eq!(ids.len(), 20);
}

// also an answer that no route gives, and one of a route that fails
#[test]
fn every_answer_has_an_id_and_the_security_headers() {
    for (path, status) in [("/healthz", 200), ("/unknown", 404), ("/broken", 500)] {
        let answer = silent(get_request(path));

        assert_eq!(answer.status(), status, "path {path}");
        assert_eq!(id_of(&answer).len(), UUID.len(), "path {path}");
        let option = answer.headers().get("x-content-type-options");
        assert_eq!(option.expect(path), "nosniff");
    }
}

// the id of the line is the id of the answer, also when a route passes on a foreign answer
#[test]
fn a_route_does_not_replace_the_id_of_its_request() {
    let answer = silent(with_id(get_request("/own-id")));

    assert_eq!(id_of(&answer), UUID);
}

// helmet runs before the routes, so a route can set its own value
#[test]
fn a_security_header_of_the_route_wins() {
    let answer = silent(get_request("/own-header"));

    let values: Vec<_> = answer.headers().get_all("x-frame-options").iter().collect();
    assert_eq!(values, ["DENY"]);
    assert_eq!(answer.headers()["referrer-policy"], "no-referrer");
}

// method, url, status and duration
#[test]
fn a_request_leaves_one_line_with_its_facts() {
    let rows = [
        ("/healthz?lang=gl", 200, "request completed"),
        ("/unknown", 404, "request completed"),
        ("/broken", 500, "request errored"),
        ("/busy", 503, "request errored"),
    ];
    for (url, status, msg) in rows {
        let output = log_of(|| {
            send(app(), get_request(url));
        });

        assert_eq!(output.lines().len(), 1, "{}", output.text());
        let line = output.line(msg);
        assert_eq!(line["req"]["method"], "GET", "url {url}");
        assert_eq!(line["req"]["url"], url);
        assert_eq!(line["res"]["statusCode"], status, "url {url}");
        assert_eq!(line["level"], 30, "url {url}");
    }
}

// a header of the answer that is no secret
#[test]
fn the_line_has_the_ordinary_headers_of_the_answer() {
    let output = log_of(|| {
        send(app(), get_request("/healthz"));
    });

    let headers = &output.line("request completed")["res"]["headers"];
    assert_eq!(headers["content-type"], "text/plain; charset=utf-8");
}

// over HTTP/2 the request holds the whole address
#[test]
fn the_url_of_the_line_has_no_host() {
    let output = log_of(|| {
        send(app(), get_request("https://bar.example/healthz?lang=gl"));
    });

    let line = output.line("request completed");
    assert_eq!(line["req"]["url"], "/healthz?lang=gl");
}

// a header is any bytes, and it can come twice
#[test]
fn unusual_headers_do_not_lose_the_line() {
    let mut request = get_request("/healthz");
    let headers = request.headers_mut();
    let latin = HeaderValue::from_bytes(b"caf\xe9").expect("the value is valid");
    headers.insert("x-place", latin);
    for value in ["leak-1", "leak-2"] {
        headers.append("cookie", HeaderValue::from_static(value));
    }
    for value in ["gl", "es"] {
        headers.append("accept-language", HeaderValue::from_static(value));
    }

    let output = log_of(|| {
        send(app(), request);
    });

    let headers = &output.line("request completed")["req"]["headers"];
    assert_eq!(headers["x-place"], "caf\u{fffd}");
    assert_eq!(headers["cookie"], "[REDACTED]");
    assert_eq!(headers["accept-language"], "gl, es");
}

// one thread works on both: the second starts while the first waits, and ends after it
#[test]
fn two_requests_at_the_same_time_keep_their_own_lines() {
    let output = log_of(|| {
        block_on(async {
            let first = app().oneshot(get_request("/waits/10"));
            let second = app().oneshot(get_request("/waits/40"));
            let (first, second) = tokio::join!(first, second);
            assert!(first.is_ok() && second.is_ok());
        });
    });

    let lines = output.lines();
    for url in ["/waits/10", "/waits/40"] {
        let own = lines.iter().filter(|line| line["req"]["url"] == url);
        let messages: Vec<&Value> = own.map(|line| &line["msg"]).collect();
        assert_eq!(messages, ["after the wait", "request completed"], "{url}");
    }
}

// the duration is in milliseconds
#[test]
fn the_line_has_the_duration_of_the_request() {
    let output = log_of(|| {
        send(app(), get_request("/slow"));
    });

    let line = output.line("request completed");
    let duration = line["responseTime"].as_f64();
    let duration = duration.expect("the line has a duration");
    assert!((40.0..5000.0).contains(&duration), "{duration} ms");
}

// the caller hangs up before the answer
#[test]
fn a_cancelled_request_leaves_the_line_request_aborted() {
    let output = log_of(|| {
        block_on(async {
            let answer = app().oneshot(with_id(get_request("/hangs")));
            let result = tokio::time::timeout(Duration::from_millis(20), answer).await;
            assert!(result.is_err(), "the route never answers");
        });
    });

    assert_eq!(output.lines().len(), 1, "{}", output.text());
    let line = output.line("request aborted");
    assert_eq!(line["level"], 30);
    assert_eq!(line["req"]["id"], UUID);
    assert_eq!(line["req"]["url"], "/hangs");
    let duration = line["responseTime"].as_f64();
    let duration = duration.expect("the line has a duration");
    assert!((15.0..5000.0).contains(&duration), "{duration} ms");
}

// the layer notes the panic and lets it go on
#[test]
fn a_panic_of_the_handler_is_logged_and_goes_on() {
    let output = log_of(|| {
        let request = with_id(get_request("/panics"));
        let result = catch_unwind(AssertUnwindSafe(|| send(app(), request)));
        let panic = result.expect_err("the panic goes on");
        assert_eq!(panic.downcast_ref(), Some(&"GET /qr/leak-me failed"));
    });

    assert_eq!(output.lines().len(), 1, "{}", output.text());
    let line = output.line("request errored");
    assert_eq!(line["level"], 30);
    assert_eq!(line["req"]["id"], UUID);
    assert!(line["responseTime"].is_number(), "{line}");
    let message = line["err"]["message"].as_str();
    assert!(message.is_some_and(|text| !text.is_empty()), "{line}");
    assert!(!output.text().contains("leak-me"), "{line}");
}

// a server that writes only errors still says which request they belong to
#[test]
fn an_error_has_its_request_at_the_level_error() {
    let output = Output::default();
    log_to("error", output.clone(), || {
        send(app(), with_id(get_request("/logs-an-error")))
    });

    assert_eq!(output.lines().len(), 1, "{}", output.text());
    assert_eq!(output.line("inside the handler")["req"]["id"], UUID);
}

// a field that a span gets later
#[test]
fn a_field_recorded_later_is_in_the_line() {
    let output = log_of(|| {
        let span = tracing::info_span!("work", orderId = tracing::field::Empty, pin = 0);
        span.record("orderId", "o-1");
        span.record("pin", "leak-me");
        span.in_scope(|| tracing::info!("inside"));
    });

    let line = output.line("inside");
    assert_eq!(line["orderId"], "o-1");
    assert_eq!(line["pin"], "[REDACTED]");
}

// the same name in a span, in the span inside it and in the line
#[test]
fn the_nearest_value_of_a_name_wins() {
    let output = log_of(|| {
        let outer = tracing::info_span!("outer", step = 1, orderId = "o-1");
        outer.in_scope(|| {
            tracing::info_span!("inner", step = 2).in_scope(|| {
                tracing::info!("from the span");
                tracing::info!(step = 3, "from the line");
            });
        });
    });

    assert_eq!(output.line("from the span")["step"], 2);
    assert_eq!(output.line("from the span")["orderId"], "o-1");
    assert_eq!(output.line("from the line")["step"], 3);
}

// names and values as the route reads them
#[test]
fn the_parsed_query_is_decoded_and_hidden() {
    let url = "/healthz?full%20name=Ana+P%C3%A9rez&%74oken=leak-1&mytoken=leak-2\
        &next=%2Fb%3Ftoken%3Dleak-3&twice=%252Fb%253Ftoken%253Dleak-4&open&&tag=a&tag=b";
    let output = log_of(|| {
        send(app(), get_request(url));
    });

    assert!(!output.text().contains("leak-"), "{}", output.text());
    let query = &output.line("request completed")["req"]["query"];
    let expected = json!({
        "full name": "Ana Pérez",
        "token": "[REDACTED]",
        "mytoken": "[REDACTED]",
        "next": "[REDACTED]",
        "twice": "[REDACTED]",
        "open": "",
        "tag": "a, b",
    });
    assert_eq!(query, &expected);
}

// a line of the handler can be found with the id of the request
#[test]
fn a_line_of_the_handler_has_the_request() {
    let output = log_of(|| {
        send(app(), with_id(get_request("/logs")));
        tracing::info!("after the request");
    });

    let line = output.line("inside the handler");
    assert_eq!(line["req"]["id"], UUID);
    assert_eq!(line["req"]["url"], "/logs");
    assert_eq!(output.line("after the request").get("req"), None);
}

// the line of a request links to its trace
#[test]
fn the_line_of_a_request_has_the_ids_of_its_trace() {
    let output = log_of(|| {
        in_active_span(|| send(app(), get_request("/healthz")));
    });

    let line = output.line("request completed");
    assert_eq!(line["trace_id"], TRACE_ID);
    assert_eq!(line["span_id"], SPAN_ID);
}

fn log_one_line_per_level() {
    tracing::trace!("trace");
    tracing::debug!("debug");
    tracing::info!("info");
    tracing::warn!("warn");
    tracing::error!("error");
}

fn whole_milliseconds(time: OffsetDateTime) -> OffsetDateTime {
    time.replace_millisecond(time.millisecond())
        .expect("the millisecond is valid")
}

/// Passes on every single write.
struct Parts(Sender<String>);

impl io::Write for Parts {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let part = String::from_utf8(bytes.to_vec()).expect("the part is UTF-8");
        self.0.send(part).expect("the test listens");
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn app() -> Router {
    Router::new()
        .route("/healthz", get(|| async { "ok" }))
        .route(
            "/broken",
            get(|| async { StatusCode::INTERNAL_SERVER_ERROR }),
        )
        .route("/busy", get(|| async { StatusCode::SERVICE_UNAVAILABLE }))
        .route(
            "/own-id",
            get(|| async { ([("x-request-id", "foreign")], "ok") }),
        )
        .route(
            "/own-header",
            get(|| async { ([("x-frame-options", "DENY")], "ok") }),
        )
        .route(
            "/slow",
            get(|| async { tokio::time::sleep(Duration::from_millis(40)).await }),
        )
        .route("/hangs", get(pending::<()>))
        .route("/waits/{milliseconds}", get(waits))
        .route("/panics", get(panics))
        .route(
            "/logs-an-error",
            get(|| async { tracing::error!("inside the handler") }),
        )
        .route(
            "/logs",
            get(|| async { tracing::info!("inside the handler") }),
        )
        .layer(middleware::from_fn(request_log))
}

fn get_request(path: &str) -> Request {
    Request::get(path)
        .body(Body::empty())
        .expect("the request is valid")
}

async fn waits(Path(milliseconds): Path<u64>) {
    tokio::time::sleep(Duration::from_millis(milliseconds)).await;
    tracing::info!("after the wait");
}

async fn panics() {
    panic!("GET /qr/leak-me failed");
}

/// The request with the id UUID.
fn with_id(mut request: Request) -> Request {
    let id = UUID.parse().expect("the id is a header value");
    request.headers_mut().insert("x-request-id", id);
    request
}

fn silent(request: Request) -> Response {
    log_to("silent", Output::default(), || send(app(), request))
}

fn answer_with_id(id: &str) -> Response {
    let mut request = get_request("/healthz");
    let id = id.parse().expect("the id is a header value");
    request.headers_mut().insert("x-request-id", id);
    silent(request)
}

/// The id in the extensions of a request, and every one in its header.
fn ids_in(request: &Request) -> (Option<String>, Vec<String>) {
    let id = request.extensions().get::<RequestId>();
    let header = request.headers().get_all("x-request-id").iter();
    let header = header.map(|id| id.to_str().expect("the id is text").to_string());
    (id.map(|id| id.0.clone()), header.collect())
}

/// The only X-Request-Id of an answer.
fn id_of(answer: &Response) -> &str {
    let ids: Vec<_> = answer.headers().get_all("x-request-id").iter().collect();
    assert_eq!(ids.len(), 1, "{ids:?}");
    ids[0].to_str().expect("the id is text")
}
