//! The span and the metric of a request.

use std::future::pending;
use std::time::Duration;

use axum::Router;
use axum::body::Body;
use axum::extract::Request;
use axum::middleware::from_fn;
use axum::routing::get;
use kernel::error::{AppError, not_found_handler};
use kernel::logging::request_log;
use opentelemetry::Context;
use opentelemetry::trace::{SpanId, SpanKind, Status, TraceContextExt};
use tower::ServiceExt;

use crate::memory::{Sent, sent_by, with_log};

const TRACE: &str = "4bf92f3577b34da6a3ce929d0e0e4736";
const PARENT: &str = "00f067aa0ba902b7";
const DURATION: &str = "http.server.request.duration";
/// The methods of HTTP beside GET.
const KNOWN: [&str; 8] = [
    "CONNECT", "DELETE", "HEAD", "OPTIONS", "PATCH", "POST", "PUT", "TRACE",
];

#[test]
fn the_span_of_a_request_has_the_name_of_its_route() {
    let sent = sent_by("info", async || {
        // Nothing of the caller belongs on a span, and the semantic conventions know many fields.
        let caller = [
            ("host", "bar"),
            ("user-agent", "phone"),
            ("x-forwarded-for", "203.0.113.7"),
        ];
        send("GET", "/orders/o-123?token=leak-me", &caller).await;
        send("GET", "/v2/inner/thing", &[]).await;
        send("GET", "/nothing/o-123", &[]).await;
    });
    let names: Vec<&str> = sent.spans.iter().map(|span| span.name.as_ref()).collect();
    assert_eq!(names[..2], ["GET /orders/{id}", "GET /v2/inner/{name}"]);
    assert_eq!(names.len(), 3);
    assert!(!names[2].contains("nothing"), "{names:?}");
    for span in &sent.spans[..2] {
        let mut found: Vec<&str> = span.attributes.iter().map(|a| a.key.as_str()).collect();
        found.sort_unstable();
        let expected = [
            "http.request.method",
            "http.response.status_code",
            "http.route",
        ];
        assert_eq!(found, expected);
    }
    for span in &sent.spans {
        assert_eq!(span.span_kind, SpanKind::Server);
        assert_eq!(span.status, Status::Unset);
        assert_eq!(span.parent_span_id, SpanId::INVALID);
    }
    assert!(sent.resource.contains("venue"), "{}", sent.resource);
}

#[test]
fn a_valid_traceparent_is_the_parent_and_a_broken_one_is_not() {
    let valid = format!("00-{TRACE}-{PARENT}-01");
    let broken = [
        String::new(),
        "leak-me".to_string(),
        format!("00-{TRACE}-{PARENT}"),
        format!("ff-{TRACE}-{PARENT}-01"),
        format!("00-{}-{PARENT}-01", "0".repeat(32)),
        format!("00-{TRACE}-{}-01", "0".repeat(16)),
        format!("00-{}-{PARENT}-01", "x".repeat(32)),
        format!("00-{}-{PARENT}-01", &TRACE[1..]),
        // A later version may have more fields. Nobody here knows what they mean.
        format!("01-{TRACE}-{PARENT}-01-00"),
    ];
    let sent = sent_by("info", async || {
        let headers = [("traceparent", valid.as_str()), ("tracestate", "leak=me")];
        assert_eq!(send("GET", "/orders/1", &headers).await, 200);
        for broken in &broken {
            let headers = [("traceparent", broken.as_str())];
            assert_eq!(send("GET", "/orders/1", &headers).await, 200);
        }
    });
    assert_eq!(sent.spans.len(), 1 + broken.len());
    let first = &sent.spans[0];
    assert_eq!(first.span_context.trace_id().to_string(), TRACE);
    assert_eq!(first.parent_span_id.to_string(), PARENT);
    // This one is free text of the caller.
    assert_eq!(first.span_context.trace_state().header(), "");
    for (span, broken) in sent.spans[1..].iter().zip(&broken) {
        assert_ne!(span.span_context.trace_id().to_string(), TRACE, "{broken}");
        assert_eq!(span.parent_span_id, SpanId::INVALID, "{broken}");
    }
}

// the caller decides that this trace is not kept, as with the Node SDK
#[test]
fn a_trace_that_is_not_sampled_sends_no_span_but_its_lines_and_numbers() {
    let header = format!("00-{TRACE}-{PARENT}-00");
    let sent = sent_by("info", async || {
        send("GET", "/orders/1", &[("traceparent", &header)]).await;
    });
    assert_eq!(sent.line("request completed")["trace_id"], TRACE);
    assert!(sent.spans.is_empty(), "{:?}", sent.spans);
    assert_eq!(sent.records.len(), 2);
    assert_eq!(sent.numbers_of(DURATION).len(), 1);
}

#[test]
fn every_line_of_a_request_has_the_trace_of_its_span() {
    let sent = sent_by("info", async || {
        // Two at the same moment, each with a pause in the middle.
        tokio::join!(send("GET", "/orders/1", &[]), send("GET", "/orders/2", &[]));
    });
    assert_eq!((sent.spans.len(), sent.lines.len()), (2, 4));
    assert_ne!(
        sent.spans[0].span_context.trace_id(),
        sent.spans[1].span_context.trace_id()
    );
    for span in &sent.spans {
        let (trace, id) = (span.span_context.trace_id(), span.span_context.span_id());
        let own = sent.lines.iter().filter(|line| {
            line["trace_id"] == trace.to_string() && line["span_id"] == id.to_string()
        });
        let own: Vec<_> = own.collect();
        assert_eq!(own.len(), 2, "{:?}", sent.lines);
        assert_eq!(own[0]["req"]["url"], own[1]["req"]["url"]);
        // The outbox reads the active span, so an event would carry the same trace.
        let works = own.iter().find(|line| line["msg"] == "works");
        let works = works.expect("the route wrote its line");
        assert_eq!(works["active"], trace.to_string());
        let records = sent.records.iter().filter(|record| {
            record
                .trace_context()
                .is_some_and(|context| context.trace_id == trace && context.span_id == id)
        });
        assert_eq!(records.count(), 2);
    }
}

// the caller hangs up while the route works
#[test]
fn a_request_without_an_answer_has_its_span_and_its_trace() {
    let sent = sent_by("info", async || {
        tokio::select! {
            biased;
            _ = send("GET", "/waits", &[]) => panic!("the route never ends"),
            () = tokio::task::yield_now() => {}
        }
    });
    // The route has begun.
    sent.line("waits");
    assert_unanswered(&sent, "GET /waits", "request aborted");
}

#[test]
fn a_request_whose_handler_panics_has_its_span_and_its_trace() {
    let sent = sent_by("info", async || {
        let request = tokio::spawn(send("GET", "/panics", &[]));
        let error = request.await.expect_err("the handler panics");
        assert!(error.is_panic());
    });
    assert_unanswered(&sent, "GET /panics", "request errored");
}

/// One span of this name, whose trace is on the line with this message, and no number: there is no
/// status for it.
fn assert_unanswered(sent: &Sent, name: &str, msg: &str) {
    let [span] = &sent.spans[..] else {
        panic!("{} spans", sent.spans.len());
    };
    assert_eq!(span.name, name);
    let line = sent.line(msg);
    let (trace, id) = (span.span_context.trace_id(), span.span_context.span_id());
    assert_eq!(line["trace_id"], trace.to_string());
    assert_eq!(line["span_id"], id.to_string());
    let numbers = sent.numbers_of(DURATION);
    assert!(numbers.is_empty(), "{numbers:?}");
}

#[test]
fn the_duration_is_counted_by_method_route_and_status() {
    let sent = sent_by("info", async || {
        for path in ["/orders/1", "/orders/2?token=leak-me", "/orders/3"] {
            send("GET", path, &[]).await;
        }
        send("GET", "/fails", &[]).await;
        send("GET", "/leak-me/1", &[]).await;
        send("GET", "/leak-me/2", &[]).await;
        // Any word is a method in HTTP, and a caller could fill the memory with them.
        send("LEAK-ME-1", "/leak-me/3", &[]).await;
        send("LEAK-ME-2", "/leak-me/4", &[]).await;
        for method in KNOWN {
            send(method, "/leak-me/5", &[]).await;
        }
    });
    let numbers = sent.numbers_of(DURATION);
    let of = |method: &str, route: Option<&str>, status: &str| {
        let mut found = numbers.iter().filter(|number| {
            let label = |name: &str| number.labels.get(name).map(String::as_str);
            label("http.request.method") == Some(method)
                && label("http.response.status_code") == Some(status)
                && route.is_none_or(|route| label("http.route") == Some(route))
        });
        let number = found.next();
        let number = number.unwrap_or_else(|| panic!("no {method} {route:?} in {numbers:?}"));
        assert!(found.next().is_none(), "{method} {route:?} in {numbers:?}");
        number
    };
    let orders = of("GET", Some("/orders/{id}"), "200");
    assert_eq!((orders.unit.as_str(), orders.count), ("s", 3));
    // Three times 20 ms. In milliseconds it would be 60.
    assert!((0.06..20.0).contains(&orders.sum), "{orders:?}");
    // The bounds of the semantic conventions. Those of the SDK are for milliseconds.
    let bounds = [
        0.005, 0.01, 0.025, 0.05, 0.075, 0.1, 0.25, 0.5, 0.75, 1.0, 2.5, 5.0, 7.5, 10.0,
    ];
    assert_eq!(orders.bounds, bounds);
    assert_eq!(of("GET", Some("/fails"), "500").count, 1);
    assert_eq!(of("GET", None, "404").count, 2);
    for method in KNOWN {
        assert_eq!(of(method, None, "404").count, 1, "{method}");
    }
    assert_eq!(of("_OTHER", None, "404").count, 2);
    assert_eq!(numbers.len(), 4 + KNOWN.len(), "{numbers:?}");

    let all = format!("{:?} {:?}", sent.numbers, sent.spans);
    for text in ["leak-me", "LEAK-ME"] {
        assert!(!all.contains(text), "{text} in {all}");
    }
}

// bearer, cookie, identity header and the query of a request that fails
#[test]
fn a_request_that_fails_sends_no_secret() {
    let sent = sent_by("trace", async || {
        let headers = [
            ("authorization", "Bearer leak-bearer"),
            ("cookie", "bp_session=leak-cookie"),
            ("x-identity", "leak-identity"),
            ("traceparent", "leak-parent"),
            ("x-forwarded-for", "leak-address"),
        ];
        let status = send("GET", "/fails?token=leak-token&lang=gl", &headers).await;
        assert_eq!(status, 500);
    });
    assert_eq!(sent.spans.len(), 1);
    let status = &sent.spans[0].status;
    assert!(matches!(status, Status::Error { .. }), "{status:?}");
    // The cause of the error, and the line of the request.
    assert_eq!(sent.records.len(), 2);
    let request = crate::logging_otlp::field(&sent.records[1], "req");
    assert!(request.is_some(), "{:?}", sent.records[1]);

    let places = [
        ("records", format!("{:?}", sent.records)),
        ("spans", format!("{:?}", sent.spans)),
        ("numbers", format!("{:?}", sent.numbers)),
        ("lines", format!("{:?}", sent.lines)),
    ];
    for (place, text) in places {
        for secret in [
            "address", "bearer", "cookie", "identity", "token", "password",
        ] {
            let secret = format!("leak-{secret}");
            assert!(!text.contains(&secret), "{secret} in the {place}: {text}");
        }
    }
}

#[test]
fn without_an_export_a_request_has_no_trace() {
    let header = format!("00-{TRACE}-{PARENT}-01");
    let lines = with_log("info", async || {
        assert_eq!(
            send("GET", "/orders/1", &[("traceparent", &header)]).await,
            200
        );
    });
    assert_eq!(lines.len(), 2);
    assert!(lines.iter().all(|line| line.get("trace_id").is_none()));

    // The same after an export has ended.
    let sent = sent_by("info", async || {
        send("GET", "/orders/1", &[]).await;
    });
    assert_eq!(sent.spans.len(), 1);
    let lines = with_log("info", async || {
        send("GET", "/orders/1", &[]).await;
    });
    assert!(lines.iter().all(|line| line.get("trace_id").is_none()));
}

/// Sends a request and gives the status of the answer.
pub async fn send(method: &str, path: &str, headers: &[(&str, &str)]) -> u16 {
    let mut request = Request::builder().method(method).uri(path);
    for (name, value) in headers {
        request = request.header(*name, *value);
    }
    let request = request.body(Body::empty()).expect("the request is valid");
    let answer = app().oneshot(request).await.expect("the router answers");
    answer.status().as_u16()
}

fn app() -> Router {
    Router::new()
        .route("/orders/{id}", get(order))
        .route("/fails", get(fails))
        .route("/waits", get(waits))
        .route("/panics", get(panics))
        .nest(
            "/v2/inner",
            Router::new().route("/{name}", get(|| async { "inner" })),
        )
        .fallback(not_found_handler)
        .layer(from_fn(request_log))
}

async fn order() {
    tokio::time::sleep(Duration::from_millis(20)).await;
    let active = Context::current().span().span_context().trace_id();
    tracing::info!(active = %active, "works");
}

async fn waits() {
    tracing::info!("waits");
    pending::<()>().await;
}

async fn panics() {
    panic!("the handler panics");
}

async fn fails() -> AppError {
    AppError::internal("login with password=leak-password and Bearer leak-bearer failed".into())
}
