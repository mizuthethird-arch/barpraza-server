//! The cases of logging.test.ts.

use axum::body::Body;
use axum::extract::Request;
use axum::http::HeaderMap;
use axum::routing::get;
use axum::{Router, middleware};
use kernel::logging::request_log;
use serde_json::json;

use crate::capture::{Output, log_of, log_to, send};

/// Logs one line with a secret under a name, at the top level and nested.
macro_rules! log_under {
    ($key:ident) => {
        log_of(|| {
            let user = json!({ stringify!($key): "leak-me" });
            tracing::info!($key = "leak-me", %user, "test");
        })
    };
}

// createLogger redaction > hides %s at the top level and when nested
#[test]
fn createlogger_redaction_hides_at_the_top_level_and_when_nested() {
    let rows = [
        ("password", log_under!(password)),
        ("pin", log_under!(pin)),
        ("token", log_under!(token)),
        ("code", log_under!(code)),
        ("cookie", log_under!(cookie)),
        ("authorization", log_under!(authorization)),
    ];
    for (key, output) in rows {
        assert!(!output.text().contains("leak-me"), "key {key}");
        let line = output.line("test");
        assert_eq!(line[key], "[REDACTED]", "key {key}");
        assert_eq!(line["user"][key], "[REDACTED]", "key {key}");
    }
}

// createLogger redaction > hides request headers and the set-cookie response header
#[test]
fn createlogger_redaction_hides_request_headers_and_the_set_cookie_response_header() {
    let output = log_of(|| {
        let headers = json!({ "authorization": "Bearer leak-me", "cookie": "sid=leak-me" });
        let req = json!({ "headers": headers });
        let res = json!({ "headers": { "set-cookie": "sid=leak-me" } });
        tracing::info!(%req, %res, "test");
    });

    assert!(!output.text().contains("leak-me"), "{}", output.text());
    let line = output.line("test");
    assert_eq!(line["req"]["headers"]["authorization"], "[REDACTED]");
    assert_eq!(line["req"]["headers"]["cookie"], "[REDACTED]");
    assert_eq!(line["res"]["headers"]["set-cookie"], "[REDACTED]");
}

// createLogger redaction > keeps ordinary fields
#[test]
fn createlogger_redaction_keeps_ordinary_fields() {
    let output = log_of(|| tracing::info!(orderId = "o-1", "test"));

    assert_eq!(output.line("test")["orderId"], "o-1");
}

// request id and helmet > reuses an incoming X-Request-Id that is a UUID
#[test]
fn request_id_and_helmet_reuses_an_incoming_x_request_id_that_is_a_uuid() {
    let id = "2b2c0f56-6f67-4d5b-9d3b-6b3b0a0f6b11";

    let headers = headers_for(Some(id));

    assert_eq!(text(&headers, "x-request-id"), id);
}

// request id and helmet > creates a new id when the incoming one is not a UUID
#[test]
fn request_id_and_helmet_creates_a_new_id_when_the_incoming_one_is_not_a_uuid() {
    let headers = headers_for(Some("not-a-uuid"));

    assert_new_id(text(&headers, "x-request-id"));
}

// request id and helmet > creates an id when none is sent
#[test]
fn request_id_and_helmet_creates_an_id_when_none_is_sent() {
    let headers = headers_for(None);

    assert_new_id(text(&headers, "x-request-id"));
}

// request id and helmet > sets helmet headers and hides x-powered-by
// The list is what helmet 8.3.0 sets without options.
#[test]
fn request_id_and_helmet_sets_helmet_headers_and_hides_x_powered_by() {
    let policy = "default-src 'self';base-uri 'self';font-src 'self' https: data:;\
        form-action 'self';frame-ancestors 'self';img-src 'self' data:;object-src 'none';\
        script-src 'self';script-src-attr 'none';style-src 'self' https: 'unsafe-inline';\
        upgrade-insecure-requests";
    let expected = [
        ("content-security-policy", policy),
        ("cross-origin-opener-policy", "same-origin"),
        ("cross-origin-resource-policy", "same-origin"),
        ("origin-agent-cluster", "?1"),
        ("referrer-policy", "no-referrer"),
        (
            "strict-transport-security",
            "max-age=31536000; includeSubDomains",
        ),
        ("x-content-type-options", "nosniff"),
        ("x-dns-prefetch-control", "off"),
        ("x-download-options", "noopen"),
        ("x-frame-options", "SAMEORIGIN"),
        ("x-permitted-cross-domain-policies", "none"),
        ("x-xss-protection", "0"),
    ];

    let headers = headers_for(None);

    for (name, value) in expected {
        assert_eq!(text(&headers, name), value, "header {name}");
    }
    assert!(!headers.contains_key("x-powered-by"));
}

// request id and helmet > writes one request log line with the request id
#[test]
fn request_id_and_helmet_writes_one_request_log_line_with_the_request_id() {
    let output = Output::default();

    let response = log_to("info", output.clone(), || {
        send(app(), get_request("/healthz"))
    });

    assert_eq!(output.lines().len(), 1, "{}", output.text());
    let req = &output.line("request completed")["req"];
    assert_eq!(req["id"], text(response.headers(), "x-request-id"));
}

// request id and helmet > keeps the token of %s out of the request log
#[test]
fn request_id_and_helmet_keeps_the_token_of_out_of_the_request_log() {
    let rows = ["/share-links/abc123secret", "/share/abc123secret?x=1"];
    for path in rows {
        let output = log_of(|| {
            send(app(), get_request(path));
        });

        assert!(!output.text().contains("abc123secret"), "path {path}");
        assert!(output.text().contains("[REDACTED]"), "path {path}");
    }
}

fn app() -> Router {
    Router::new()
        .route("/healthz", get(|| async { "ok" }))
        .layer(middleware::from_fn(request_log))
}

fn get_request(path: &str) -> Request {
    Request::get(path)
        .body(Body::empty())
        .expect("the request is valid")
}

/// The headers of the answer to a request with this X-Request-Id.
fn headers_for(id: Option<&str>) -> HeaderMap {
    let mut request = get_request("/healthz");
    if let Some(id) = id {
        let id = id.parse().expect("the id is a header value");
        request.headers_mut().insert("x-request-id", id);
    }
    let response = log_to("silent", Output::default(), || send(app(), request));
    response.headers().clone()
}

fn text<'a>(headers: &'a HeaderMap, name: &str) -> &'a str {
    let value = headers.get(name);
    let value = value.unwrap_or_else(|| panic!("no {name} in {headers:?}"));
    value.to_str().expect("the header is text")
}

/// 36 characters: hexadecimal digits in lower case and hyphens.
fn assert_new_id(id: &str) {
    let is_allowed = |letter| matches!(letter, '0'..='9' | 'a'..='f' | '-');
    assert!(id.len() == 36 && id.chars().all(is_allowed), "{id}");
}
