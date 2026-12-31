//! Rules of the log lines and of the request layer that the original suites do not check.

use std::collections::HashSet;
use std::time::Duration;

use axum::body::Body;
use axum::extract::Request;
use axum::http::StatusCode;
use axum::response::Response;
use axum::routing::get;
use axum::{Router, middleware};
use kernel::logging::request_log;
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;

use crate::capture::{Output, log_of, log_to, send};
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
    let output = log_of(|| tracing::info!("now"));

    let line = output.line("now");
    let text = line["time"].as_str().expect("the line has a time");
    assert_eq!(text.len(), "2026-12-31T23:59:59.000Z".len(), "{text}");
    assert!(text.ends_with('Z'), "{text}");
    let time = OffsetDateTime::parse(text, &Rfc3339).expect("the time is RFC 3339");
    let age = (OffsetDateTime::now_utc() - time).whole_seconds();
    assert!((0..60).contains(&age), "{text} is {age} s old");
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
        "2b2c0f566-f67-4d5b-9d3b-6b3b0a0f6b11".to_string(),
    ];
    for id in replaced {
        let answer = answer_with_id(&id);
        let new_id = id_of(&answer);
        assert_ne!(new_id, id, "id {id:?}");
        assert_eq!(new_id.len(), UUID.len(), "id {id:?} became {new_id}");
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

// a line of the handler can be found with the id of the request
#[test]
fn a_line_of_the_handler_has_the_request() {
    let output = log_of(|| {
        let mut request = get_request("/logs");
        let id = UUID.parse().expect("the id is a header value");
        request.headers_mut().insert("x-request-id", id);
        send(app(), request);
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

fn app() -> Router {
    Router::new()
        .route("/healthz", get(|| async { "ok" }))
        .route(
            "/broken",
            get(|| async { StatusCode::INTERNAL_SERVER_ERROR }),
        )
        .route(
            "/own-header",
            get(|| async { ([("x-frame-options", "DENY")], "ok") }),
        )
        .route(
            "/slow",
            get(|| async { tokio::time::sleep(Duration::from_millis(40)).await }),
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

fn silent(request: Request) -> Response {
    log_to("silent", Output::default(), || send(app(), request))
}

fn answer_with_id(id: &str) -> Response {
    let mut request = get_request("/healthz");
    let id = id.parse().expect("the id is a header value");
    request.headers_mut().insert("x-request-id", id);
    silent(request)
}

/// The only X-Request-Id of an answer.
fn id_of(answer: &Response) -> &str {
    let ids: Vec<_> = answer.headers().get_all("x-request-id").iter().collect();
    assert_eq!(ids.len(), 1, "{ids:?}");
    ids[0].to_str().expect("the id is text")
}
