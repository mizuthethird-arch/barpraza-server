//! The body rules of express.json, in front of every guard.

mod http_tools;

use std::io;
use std::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::task::{Context, Poll};

use axum::body::{Body, Bytes};
use axum::extract::Request;
use axum::http::Extensions;
use axum::middleware::{Next, from_fn};
use axum::response::Response;
use axum::routing::post;
use axum::{Json, Router};
use futures_core::Stream;
use http_tools::{Answer, ask, bare, error, run, send, serve};
use kernel::error::{AppError, ErrorCode};
use kernel::http::{JsonBody, ServiceOptions, create_service, raw_body};
use serde::Deserialize;
use serde_json::{Value, json};

const LIMIT: usize = 102_400;
const SECRET: &str = "leak-me";

#[test]
fn broken_json_answers_400_before_the_guard() {
    let lines = run("trace", async {
        for body in [
            r#"{"name":"leak-me""#,
            "leak-me",
            r#"{"a":1} leak-me"#,
            "{leak-me}",
        ] {
            let answer = send(&app(), json_to("/thing", body)).await;
            assert_malformed(&answer, body);
        }
        let answer = send(&app(), json_to("/thing", r#"{"name":"Anna"}"#)).await;
        assert_eq!(answer.status, 401);
    });
    let completed = lines
        .iter()
        .filter(|line| line["msg"] == "request completed" && line["res"]["statusCode"] == 400);
    assert_eq!(completed.count(), 4, "{lines:?}");
    assert!(!format!("{lines:?}").contains(SECRET), "{lines:?}");
}

#[test]
fn body_over_100_kb_answers_413_before_the_guard() {
    let lines = run("info", async {
        let app = app();
        for with_length in [true, false] {
            for (size, status) in [(LIMIT, 401), (LIMIT + 1, 413), (10 * LIMIT, 413)] {
                let mut request = json_to("/thing", sized(size));
                if with_length {
                    request.headers_mut().insert("content-length", size.into());
                }
                let answer = send(&app, request).await;
                assert_eq!(answer.status, status, "{size} {with_length}");
                if status == 413 {
                    assert_too_large(&answer);
                }
            }
        }
    });
    let logged = lines
        .iter()
        .filter(|line| line["msg"] == "request completed" && line["res"]["statusCode"] == 413);
    assert_eq!(logged.count(), 4, "{lines:?}");
}

#[test]
fn known_path_with_other_method_answers_404() {
    run("silent", async {
        for method in ["GET", "PUT", "DELETE", "PATCH", "OPTIONS"] {
            let answer = send(&app(), bare(method, "/thing")).await;
            assert_eq!(answer.status, 404, "{method}");
            assert_eq!(answer.json(), error("not_found", "Route not found"));
        }
    });
}

#[test]
fn missing_or_other_body_counts_as_none() {
    run("silent", async {
        let good = r#"{"name":"Anna"}"#;
        let others = [
            "text/plain",
            "application/vnd.api+json",
            "application/problem+json",
            "application/jsonp",
            "text/json",
            "application/x-www-form-urlencoded",
            "nonsense",
            "",
        ];
        let mut requests = vec![("no body", bare("POST", "/open"))];
        for content_type in others {
            requests.push((content_type, body_of("/open", content_type, good)));
        }
        let mut untyped = body_of("/open", "", good);
        untyped.headers_mut().remove("content-type");
        requests.push(("no content type", untyped));

        for (name, request) in requests {
            let answer = send(&app(), request).await;
            assert_eq!(answer.status, 400, "{name}");
            let expected = error("validation_error", "Name is missing");
            assert_eq!(answer.json(), expected, "{name}");
        }
    });
}

#[test]
fn json_is_read_whatever_the_form_of_its_content_type() {
    run("silent", async {
        for content_type in [
            "application/json",
            "application/json; charset=utf-8",
            "application/json;charset=UTF-8",
            "Application/JSON",
            "APPLICATION/JSON ; charset=utf-8",
            "application/json; charset=\"utf-8\"",
        ] {
            let request = body_of("/open", content_type, r#"{"name":"Anna"}"#);
            let answer = send(&app(), request).await;
            assert_eq!(answer.json(), json!({ "name": "Anna" }), "{content_type}");
        }
        for charset in ["iso-8859-1", "utf-16", "UTF-16LE", "windows-1252"] {
            let content_type = format!("application/json; charset={charset}");
            let request = body_of("/open", &content_type, r#"{"name":"Anna"}"#);
            assert_malformed(&send(&app(), request).await, charset);
        }
    });
}

// express.json is strict: only an object or a list is a body
#[test]
fn a_bare_value_is_refused_and_a_list_is_not() {
    run("silent", async {
        for body in [r#""text""#, "42", "-1.5", "true", "null", "   ", " 7 "] {
            let answer = send(&app(), json_to("/echo", body)).await;
            assert_malformed(&answer, body);
        }
        for body in ["[]", "{}", "[1,\"a\"]", "\r\n\t {\"a\": null} \n"] {
            let answer = send(&app(), json_to("/echo", body)).await;
            let parsed: Value = serde_json::from_str(body).expect("this is JSON");
            let expected = json!({ "raw": body, "parsed": parsed });
            assert_eq!(answer.json(), expected, "{body:?}");
        }
    });
}

#[test]
fn an_empty_json_body_is_an_empty_object_only_with_its_length() {
    run("silent", async {
        let mut request = json_to("/echo", "");
        request.headers_mut().insert("content-length", 0.into());
        let answer = send(&app(), request).await;
        assert_eq!(answer.json(), json!({ "raw": "", "parsed": {} }));

        // Without the header there is no body.
        let answer = send(&app(), json_to("/echo", "")).await;
        assert_eq!(answer.json(), json!({ "raw": "", "parsed": null }));
    });
}

// it is never unpacked: a small body could become a large one
#[test]
fn a_compressed_body_is_refused() {
    run("silent", async {
        for encoding in ["gzip", "br", "deflate", "GZIP", "gzip, gzip"] {
            let mut request = json_to("/echo", r#"{"name":"Anna"}"#);
            let value = encoding.parse().expect("the header is valid");
            request.headers_mut().insert("content-encoding", value);
            assert_malformed(&send(&app(), request).await, encoding);
        }
        // Two headers are one list.
        for encodings in [["identity", "gzip"], ["gzip", "identity"]] {
            let mut request = json_to("/echo", r#"{"name":"Anna"}"#);
            for encoding in encodings {
                let value = encoding.parse().expect("the header is valid");
                request.headers_mut().append("content-encoding", value);
            }
            assert_malformed(&send(&app(), request).await, &encodings.join(" and "));
        }
        // `identity` means that it is not compressed.
        for encoding in ["identity", "Identity"] {
            let mut request = json_to("/echo", r#"{"a":1}"#);
            let value = encoding.parse().expect("the header is valid");
            request.headers_mut().insert("content-encoding", value);
            let answer = send(&app(), request).await;
            assert_eq!(answer.json()["parsed"], json!({ "a": 1 }), "{encoding}");
        }
    });
}

#[test]
fn bytes_that_are_not_utf_8_are_refused() {
    run("silent", async {
        for body in [
            &b"{\"name\":\"\xff\"}"[..],
            b"{\"name\":\"Jos\xe9\"}",
            b"\xff\xfe{\0}\0",
            b"{\"name\":\"\xed\xa0\x80\"}",
        ] {
            let answer = send(&app(), json_to("/echo", body.to_vec())).await;
            assert_malformed(&answer, &String::from_utf8_lossy(body));
        }
        let body = r#"{"name":"Xoán 🍺 \u00f1"}"#;
        let answer = send(&app(), json_to("/echo", body)).await;
        let expected = json!({ "raw": body, "parsed": { "name": "Xoán 🍺 ñ" } });
        assert_eq!(answer.json(), expected);
    });
}

#[test]
fn a_value_that_does_not_fit_gets_a_fixed_text() {
    let lines = run("trace", async {
        let bodies = [
            r#"{"name":{"leak-me":1}}"#,
            r#"{"name":"Anna","leak-me":1}"#,
            r#"{"name":"Anna","size":"leak-me"}"#,
            r#"["leak-me",["leak-me"]]"#,
            "{}",
        ];
        let mut messages = Vec::new();
        for body in bodies {
            let answer = send(&app(), json_to("/open", body)).await;
            assert_eq!(answer.status, 400, "{body}");
            let answer = answer.json();
            assert_eq!(answer["error"]["code"], "validation_error", "{body}");
            let message = answer["error"]["message"].as_str().map(String::from);
            messages.push(message.expect("there is a message"));
        }
        assert!(!messages[0].is_empty());
        // That is the text of the route for a missing body, and here there is one.
        assert_ne!(messages[0], "Name is missing");
        assert!(!messages[0].contains("name"), "{messages:?}");
        messages.dedup();
        assert_eq!(messages.len(), 1, "{messages:?}");
    });
    let log = format!("{lines:?}");
    for text in [SECRET, "unknown field", "missing field", "invalid type"] {
        assert!(!log.contains(text), "{text} in {log}");
    }
}

// Express reads the body before it looks for the route
#[test]
fn the_body_is_checked_before_the_route_is_known() {
    run("silent", async {
        for path in ["/nope", "/healthz"] {
            assert_malformed(&send(&app(), json_to(path, "{")).await, path);
            assert_too_large(&send(&app(), json_to(path, sized(LIMIT + 1))).await);
            assert_eq!(send(&app(), json_to(path, "{}")).await.status, 404);
        }
    });
}

// a photo or a file goes to its route, which has a limit of its own
#[test]
fn a_route_that_reads_the_body_itself_gets_its_exact_bytes() {
    run("silent", async {
        // Spaces, a line end and a name that comes twice: each is gone in a text made from the value.
        let json = " {\"name\" : \"Anna\",\n \"name\":\"\\u0041na\"}\n";
        for (content_type, text) in [
            ("text/plain", "x".repeat(2 * LIMIT)),
            ("application/json", json.to_string()),
        ] {
            let request = body_of("/bytes", content_type, text.clone());
            let answer = send(&app(), request).await;
            assert_eq!(answer.status, 200, "{content_type}");
            assert_eq!(answer.text, text, "{content_type}");
        }
    });
}

// over a real connection in pieces nobody knows the size before the end
#[test]
fn a_body_in_pieces_has_the_same_limit() {
    run("silent", async {
        let address = serve(app()).await;
        for (size, status, text) in [(LIMIT, 401, "No session"), (LIMIT + 1, 413, "too large")] {
            let mut request = b"POST /thing HTTP/1.1\r\nHost: bar\r\nConnection: close\r\n\
                Content-Type: application/json\r\nTransfer-Encoding: chunked\r\n\r\n"
                .to_vec();
            for piece in sized(size).as_bytes().chunks(10_000) {
                request.extend(format!("{:x}\r\n", piece.len()).as_bytes());
                request.extend(piece);
                request.extend(b"\r\n");
            }
            request.extend(b"0\r\n\r\n");
            let answer = ask(address, &request).await;
            let start = format!("HTTP/1.1 {status} ");
            assert!(answer.starts_with(&start), "{size}: {answer}");
            assert!(answer.contains(text), "{size}: {answer}");
        }
    });
}

// a caller that sends one byte and stays would hold its request for ever
#[test]
fn a_body_that_never_gets_complete_is_refused_after_30_seconds() {
    run("silent", async {
        // The clock jumps to the next end of a wait as soon as everybody waits.
        tokio::time::pause();
        let address = serve(app()).await;
        let start = tokio::time::Instant::now();
        let request = b"POST /open HTTP/1.1\r\nHost: bar\r\nConnection: close\r\n\
            Content-Type: application/json\r\nContent-Length: 100\r\n\r\n{";
        let answer = ask(address, request).await;
        assert!(answer.starts_with("HTTP/1.1 400 "), "{answer}");
        assert!(answer.contains("Malformed request"), "{answer}");
        assert_eq!(start.elapsed().as_secs(), 30);
    });
}

#[test]
fn a_body_without_an_end_is_not_read_into_memory() {
    run("silent", async {
        let taken = Arc::new(AtomicUsize::new(0));
        let body = Body::from_stream(Endless(taken.clone()));
        assert_too_large(&send(&app(), json_to("/thing", body)).await);
        let taken = taken.load(Ordering::SeqCst);
        assert!(taken <= 200_000, "{taken} bytes");
    });
}

// as in JavaScript
#[test]
fn the_last_one_of_two_equal_names_counts() {
    run("silent", async {
        let body = r#"{"name":"Anna","size":1,"size":2}"#;
        let answer = send(&app(), json_to("/open", body)).await;
        assert_eq!(answer.json(), json!({ "name": "Anna", "size": 2 }));
    });
}

/// A body that says nothing about its length and counts the bytes that were taken.
struct Endless(Arc<AtomicUsize>);

impl Stream for Endless {
    type Item = io::Result<Vec<u8>>;

    fn poll_next(self: Pin<&mut Self>, _context: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        let taken = self.0.fetch_add(10_000, Ordering::SeqCst);
        // It ends all the same, so that a wrong limit does not fill the memory.
        Poll::Ready((taken < 20_000_000).then(|| Ok(vec![b' '; 10_000])))
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Thing {
    name: String,
    size: Option<u32>,
}

/// /thing has a guard, the other routes are open.
fn app() -> Router {
    let guarded = Router::new()
        .route("/thing", post(thing))
        .layer(from_fn(guard));
    let routes = Router::new()
        .route("/open", post(thing))
        .route("/echo", post(echo))
        .route("/bytes", post(|bytes: Bytes| async { bytes }))
        .merge(guarded);
    create_service(ServiceOptions::new(|| async { true }), routes)
}

/// Nobody has a session here.
async fn guard(_request: Request, _next: Next) -> Result<Response, AppError> {
    Err(AppError::new(ErrorCode::SessionExpired, "No session"))
}

async fn thing(JsonBody(thing): JsonBody<Thing>) -> Result<Json<Value>, AppError> {
    let missing = || AppError::new(ErrorCode::ValidationError, "Name is missing");
    let thing = thing.ok_or_else(missing)?;
    Ok(Json(match thing.size {
        Some(size) => json!({ "name": thing.name, "size": size }),
        None => json!({ "name": thing.name }),
    }))
}

async fn echo(extensions: Extensions, JsonBody(parsed): JsonBody<Value>) -> Json<Value> {
    Json(json!({ "raw": raw_body(&extensions), "parsed": parsed }))
}

fn json_to(path: &str, body: impl Into<Body>) -> Request {
    body_of(path, "application/json", body)
}

fn body_of(path: &str, content_type: &str, body: impl Into<Body>) -> Request {
    Request::post(path)
        .header("content-type", content_type)
        .body(body.into())
        .expect("the request is valid")
}

/// Good JSON of this many bytes.
fn sized(bytes: usize) -> String {
    let start = r#"{"name":""#;
    let end = r#""}"#;
    let fill = "x".repeat(bytes - start.len() - end.len());
    format!("{start}{fill}{end}")
}

fn assert_malformed(answer: &Answer, name: &str) {
    assert_eq!(answer.status, 400, "{name}");
    let expected = error("bad_request", "Malformed request");
    assert_eq!(answer.json(), expected, "{name}");
    assert_eq!(answer.headers["x-content-type-options"], "nosniff");
}

fn assert_too_large(answer: &Answer) {
    assert_eq!(answer.status, 413);
    let expected = error("payload_too_large", "Request body too large");
    assert_eq!(answer.json(), expected);
    assert_eq!(answer.headers["x-content-type-options"], "nosniff");
}
