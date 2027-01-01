//! The router base. The first 21 cases are those of `create-service.test.ts` and `ping.test.ts`.

mod common;
mod http_tools;

use std::net::SocketAddr;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use axum::body::Body;
use axum::extract::{ConnectInfo, Request};
use axum::http::{Extensions, HeaderValue, StatusCode};
use axum::routing::{get, post, put};
use axum::{Json, Router};
use common::database;
use http_tools::{Answer, ask, bare, error, run, send, serve};
use kernel::config::TrustProxy;
use kernel::error::{AppError, ErrorCode};
use kernel::http::{JsonBody, ServiceOptions, client_ip, create_service, raw_body};
use serde_json::{Value, json};
use sqlx::mysql::MySqlPool;

#[test]
fn createservice_answers_healthz_with_status_ok() {
    run("silent", async {
        let answer = send(&app(up()), bare("GET", "/healthz")).await;
        assert_health(&answer, 200, "ok");
    });
}

#[test]
fn createservice_answers_readyz_with_status_ok_when_the_database_ping_works() {
    run("silent", async {
        let answer = send(&app(up()), bare("GET", "/readyz")).await;
        assert_health(&answer, 200, "ok");
    });
}

#[test]
fn createservice_answers_readyz_with_503_unavailable_when_the_ping_returns_false() {
    run("silent", async {
        let app = app(ServiceOptions::new(|| async { false }));
        let answer = send(&app, bare("GET", "/readyz")).await;
        assert_health(&answer, 503, "unavailable");
    });
}

#[test]
fn createservice_answers_readyz_with_503_unavailable_when_the_ping_throws() {
    run("silent", async {
        let app = app(ServiceOptions::new(|| async { failing_ping().is_ok() }));
        let answer = send(&app, bare("GET", "/readyz")).await;
        assert_health(&answer, 503, "unavailable");
    });
}

#[test]
fn createservice_returns_404_not_found_for_unknown_routes() {
    run("silent", async {
        let answer = send(&app(up()), bare("GET", "/nope")).await;
        assert_error(&answer, 404, "not_found", "Route not found");
    });
}

#[test]
fn createservice_maps_a_thrown_apperror_to_error_code_message() {
    run("silent", async {
        let answer = send(&app(up()), bare("GET", "/boom")).await;
        assert_error(&answer, 403, "forbidden", "Not allowed");
    });
}

#[test]
fn createservice_hides_the_details_of_unexpected_errors_behind_internal() {
    run("silent", async {
        let answer = send(&app(up()), bare("GET", "/crash")).await;
        assert_error(&answer, 500, "internal", "Internal server error");
        assert!(!answer.text.contains("SQL"), "{}", answer.text);
    });
}

// the logger belongs to the process now, so the case looks at the line of the level info
#[test]
fn createservice_defaults_creates_an_info_logger_when_no_logger_or_level_is_given() {
    let lines = run("info", async {
        let app = create_service(up(), Router::new());
        assert_eq!(send(&app, bare("GET", "/healthz")).await.status, 200);
    });
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert_eq!(lines[0]["level"], 30);
    assert_eq!(lines[0]["msg"], "request completed");
    assert_eq!(lines[0]["req"]["url"], "/healthz");
}

#[test]
fn health_contract_answers_api_health_check_like_healthz_for_the_legacy_docker_healthcheck() {
    run("silent", async {
        let answer = send(&app(up()), bare("GET", "/api/health-check")).await;
        assert_health(&answer, 200, "ok");
    });
}

#[test]
fn health_contract_answers_readyz_200_when_mysql_and_rabbitmq_both_answer() {
    run("silent", async {
        let app = app(up().ping_bus(|| async { true }));
        let answer = send(&app, bare("GET", "/readyz")).await;
        assert_health(&answer, 200, "ok");
    });
}

#[test]
fn health_contract_answers_readyz_503_when_rabbitmq_does_not_answer() {
    run("silent", async {
        let app = app(up().ping_bus(|| async { false }));
        let answer = send(&app, bare("GET", "/readyz")).await;
        assert_health(&answer, 503, "unavailable");
    });
}

#[test]
fn health_contract_answers_readyz_503_when_the_rabbitmq_ping_throws() {
    run("silent", async {
        let app = app(up().ping_bus(|| async { failing_ping().is_ok() }));
        let answer = send(&app, bare("GET", "/readyz")).await;
        assert_health(&answer, 503, "unavailable");
    });
}

#[test]
fn health_contract_does_not_call_the_rabbitmq_ping_when_mysql_is_down() {
    run("silent", async {
        let calls = Arc::new(AtomicUsize::new(0));
        let counter = calls.clone();
        let options = ServiceOptions::new(|| async { false }).ping_bus(move || {
            counter.fetch_add(1, Ordering::SeqCst);
            async { true }
        });
        let answer = send(&app(options), bare("GET", "/readyz")).await;
        assert_health(&answer, 503, "unavailable");
        assert_eq!(calls.load(Ordering::SeqCst), 0);
    });
}

#[test]
fn t037_trust_proxy_trusts_one_proxy_hop_by_default() {
    run("silent", async {
        let request = from("127.0.0.1", &["203.0.113.7, 10.0.0.2"]);
        let answer = send(&app(up()), request).await;
        assert_eq!(answer.json(), json!({ "ip": "10.0.0.2" }));
    });
}

#[test]
fn t037_trust_proxy_uses_the_configured_hop_count() {
    run("silent", async {
        let app = app(up().trust_proxy(TrustProxy::Hops(2)));
        let request = from("127.0.0.1", &["203.0.113.7, 10.0.0.2"]);
        let answer = send(&app, request).await;
        assert_eq!(answer.json(), json!({ "ip": "203.0.113.7" }));
    });
}

#[test]
fn createservice_raw_body_keeps_the_exact_json_bytes_next_to_the_parsed_body_for_webhook_signatures()
 {
    run("silent", async {
        let text = r#"{"b": 1,  "a":"x"}"#;
        let request = Request::post("/hook")
            .header("content-type", "application/json")
            .body(Body::from(text))
            .expect("the request is valid");
        let answer = send(&app(up()), request).await;
        let expected = json!({ "raw": text, "parsed": { "b": 1, "a": "x" } });
        assert_eq!(answer.json(), expected);
    });
}

#[test]
fn createservice_raw_body_answers_an_empty_string_when_there_was_no_json_body() {
    run("silent", async {
        let answer = send(&app(up()), bare("POST", "/hook")).await;
        assert_eq!(answer.json(), json!({ "raw": "", "parsed": null }));
    });
}

#[test]
fn get_v1_ping_on_a_real_mysql_answers_pong_after_reaching_the_database() {
    run("silent", async {
        let pool = database(file!(), "pong").await.pool(2);
        let answer = send(&sample(&pool, &pool), bare("GET", "/v1/ping")).await;
        assert_health(&answer, 200, "pong");
    });
}

#[test]
fn get_v1_ping_on_a_real_mysql_answers_healthz_and_readyz() {
    run("silent", async {
        let pool = database(file!(), "both answer").await.pool(2);
        let app = sample(&pool, &pool);
        assert_eq!(send(&app, bare("GET", "/healthz")).await.status, 200);
        assert_eq!(send(&app, bare("GET", "/readyz")).await.status, 200);
    });
}

#[test]
fn get_v1_ping_on_a_real_mysql_answers_readyz_503_and_healthz_200_when_rabbitmq_is_down() {
    run("silent", async {
        let db = database(file!(), "bus is down").await;
        let bus = db.pool(1);
        bus.close().await;
        let app = sample(&db.pool(2), &bus);
        assert_eq!(send(&app, bare("GET", "/healthz")).await.status, 200);
        let answer = send(&app, bare("GET", "/api/health-check")).await;
        assert_eq!(answer.status, 200);
        assert_eq!(send(&app, bare("GET", "/readyz")).await.status, 503);
    });
}

#[test]
fn get_v1_ping_on_a_real_mysql_answers_404_in_the_error_format_for_an_unknown_route() {
    run("silent", async {
        let pool = database(file!(), "unknown route").await.pool(2);
        let answer = send(&sample(&pool, &pool), bare("GET", "/v1/nope")).await;
        assert_error(&answer, 404, "not_found", "Route not found");
    });
}

// the answer is never remembered, and /healthz asks nobody
#[test]
fn readyz_asks_again_each_time() {
    run("silent", async {
        let is_up = Arc::new(AtomicBool::new(false));
        let asked = is_up.clone();
        let app = app(ServiceOptions::new(move || {
            let answer = asked.load(Ordering::SeqCst);
            async move { answer }
        }));
        assert_eq!(send(&app, bare("GET", "/readyz")).await.status, 503);
        assert_eq!(send(&app, bare("GET", "/healthz")).await.status, 200);
        is_up.store(true, Ordering::SeqCst);
        assert_eq!(send(&app, bare("GET", "/readyz")).await.status, 200);
        is_up.store(false, Ordering::SeqCst);
        assert_eq!(send(&app, bare("GET", "/readyz")).await.status, 503);
    });
}

#[test]
fn every_answer_has_the_security_headers_and_one_log_line() {
    let paths = [
        ("/healthz", 200),
        ("/readyz", 200),
        ("/boom", 403),
        ("/crash", 500),
        ("/nope", 404),
    ];
    let lines = run("info", async {
        for (path, status) in paths {
            let answer = send(&app(up()), bare("GET", path)).await;
            assert_eq!(answer.status, status, "{path}");
            assert_eq!(answer.headers["x-content-type-options"], "nosniff");
            assert_eq!(answer.headers["x-frame-options"], "SAMEORIGIN", "{path}");
            assert!(answer.headers.contains_key("x-request-id"), "{path}");
        }
    });
    for (path, status) in paths {
        let statuses: Vec<&Value> = lines
            .iter()
            .filter(|line| line["req"]["url"] == path && line.get("res").is_some())
            .map(|line| &line["res"]["statusCode"])
            .collect();
        assert_eq!(statuses, [status], "{path} in {lines:?}");
    }
}

#[test]
fn a_known_path_with_another_method_is_404_everywhere() {
    run("silent", async {
        let app = app(up());
        let mut with_allow = Vec::new();
        for (method, path) in [
            ("POST", "/healthz"),
            ("DELETE", "/readyz"),
            ("PUT", "/api/health-check"),
            ("POST", "/boom"),
            ("GET", "/hook"),
            ("PATCH", "/v2/inner/thing"),
            ("OPTIONS", "/healthz"),
            ("OPTIONS", "/hook"),
            ("OPTIONS", "/v2/inner/thing"),
            ("OPTIONS", "/nope"),
        ] {
            let answer = send(&app, bare(method, path)).await;
            assert_eq!(answer.status, 404, "{method} {path}");
            let expected = error("not_found", "Route not found");
            assert_eq!(answer.json(), expected, "{method} {path}");
            if let Some(allow) = answer.headers.get("allow") {
                with_allow.push(format!("{method} {path}: {allow:?}"));
            }
        }
        // The header would show that the path exists.
        assert!(with_allow.is_empty(), "404 with Allow: {with_allow:#?}");
        // A route that answers for itself says what it wants.
        for (method, status) in [("PUT", 405), ("OPTIONS", 204)] {
            let answer = send(&app, bare(method, "/own")).await;
            assert_eq!(answer.status, status, "{method}");
            let allow = answer.headers.get("allow");
            assert_eq!(allow, Some(&HeaderValue::from_static("GET")), "{method}");
        }
        assert_eq!(send(&app, bare("GET", "/v2/inner/thing")).await.status, 200);
    });
}

#[test]
fn client_ip_counts_the_hops_from_the_right() {
    let cases: &[(u32, &[&str], &str)] = &[
        (0, &["203.0.113.7, 10.0.0.2"], "192.0.2.1"),
        (0, &[], "192.0.2.1"),
        (1, &[], "192.0.2.1"),
        (1, &["203.0.113.7"], "203.0.113.7"),
        (2, &["198.51.100.9, 203.0.113.7, 10.0.0.2"], "203.0.113.7"),
        // more hops than entries
        (9, &["203.0.113.7, 10.0.0.2"], "203.0.113.7"),
        (9, &[], "192.0.2.1"),
        // several headers are one list
        (1, &["203.0.113.7", "10.0.0.2"], "10.0.0.2"),
        (2, &["203.0.113.7", "10.0.0.2"], "203.0.113.7"),
        (
            3,
            &["198.51.100.9, 203.0.113.7", "10.0.0.2"],
            "198.51.100.9",
        ),
        // spaces do not count
        (2, &["  203.0.113.7  ,10.0.0.2 "], "203.0.113.7"),
        // the first entry that is no address ends the walk
        (1, &["203.0.113.7, unknown"], "192.0.2.1"),
        (2, &["unknown, 10.0.0.2"], "10.0.0.2"),
        (9, &["203.0.113.7, unknown, 10.0.0.2"], "10.0.0.2"),
        (9, &["203.0.113.7,, 10.0.0.2"], "10.0.0.2"),
        (9, &["203.0.113.7", "\u{ff}"], "192.0.2.1"),
        (1, &[""], "192.0.2.1"),
        (1, &["203.0.113.999"], "192.0.2.1"),
        // IPv6
        (1, &["2001:db8::7"], "2001:db8::7"),
        (2, &["2001:DB8:0::7, 10.0.0.2"], "2001:db8::7"),
        // one caller has one address, whatever the form
        (1, &["::ffff:203.0.113.7"], "203.0.113.7"),
    ];
    run("silent", async {
        let mut faults = Vec::new();
        for (hops, forwarded, expected) in cases {
            let app = app(up().trust_proxy(TrustProxy::Hops(*hops)));
            let answer = send(&app, from("192.0.2.1", forwarded)).await.json();
            if answer["ip"] != *expected {
                faults.push(format!("{hops} {forwarded:?}: {answer}, not {expected}"));
            }
        }
        assert!(faults.is_empty(), "{faults:#?}");
    });
}

#[test]
fn client_ip_takes_the_first_address_that_is_not_in_the_list() {
    let cases: &[(&[&str], &str, &[&str], &str)] = &[
        (&["10.0.0.0/8"], "10.0.0.1", &["203.0.113.7"], "203.0.113.7"),
        (&["10.0.0.1"], "10.0.0.1", &["203.0.113.7"], "203.0.113.7"),
        // a stranger cannot name an address
        (&["10.0.0.0/8"], "192.0.2.1", &["203.0.113.7"], "192.0.2.1"),
        // what stands left of the first stranger is a claim of that stranger
        (
            &["10.0.0.0/8"],
            "10.0.0.1",
            &["198.51.100.9, 203.0.113.7, 10.0.0.2"],
            "203.0.113.7",
        ),
        // all are trusted
        (
            &["10.0.0.0/8"],
            "10.0.0.1",
            &["10.0.0.3, 10.0.0.2"],
            "10.0.0.3",
        ),
        (
            &["192.0.2.1", "10.0.0.0/8"],
            "192.0.2.1",
            &["203.0.113.7, 10.9.9.9"],
            "203.0.113.7",
        ),
        // both edges of a range
        (
            &["10.0.0.0/30"],
            "10.0.0.3",
            &["203.0.113.7"],
            "203.0.113.7",
        ),
        (&["10.0.0.0/30"], "10.0.0.4", &["203.0.113.7"], "10.0.0.4"),
        (
            &["10.0.0.9/30"],
            "10.0.0.8",
            &["203.0.113.7"],
            "203.0.113.7",
        ),
        (&["0.0.0.0/0"], "192.0.2.1", &["203.0.113.7"], "203.0.113.7"),
        // IPv6, also an IPv4 address in the form of IPv6, as a socket for both gives it
        (&["fd00::/8"], "fd12::1", &["2001:db8::7"], "2001:db8::7"),
        (
            &["fd00::/8"],
            "2001:db8::1",
            &["203.0.113.7"],
            "2001:db8::1",
        ),
        (&["::/0"], "fd12::1", &["2001:db8::7"], "2001:db8::7"),
        (
            &["10.0.0.0/8"],
            "::ffff:10.0.0.1",
            &["203.0.113.7"],
            "203.0.113.7",
        ),
        (&["10.0.0.0/8"], "::ffff:192.0.2.1", &[], "192.0.2.1"),
        // and a range in that form for an IPv4 address
        (
            &["::ffff:10.0.0.0/104"],
            "10.255.0.1",
            &["203.0.113.7"],
            "203.0.113.7",
        ),
        (
            &["::ffff:10.0.0.0/104"],
            "11.0.0.1",
            &["203.0.113.7"],
            "11.0.0.1",
        ),
        (&["::/0"], "192.0.2.1", &["203.0.113.7"], "203.0.113.7"),
        // garbage
        (
            &["10.0.0.0/8"],
            "10.0.0.1",
            &["203.0.113.7, x, 10.0.0.2"],
            "10.0.0.2",
        ),
    ];
    run("silent", async {
        let mut faults = Vec::new();
        for (trusted, connection, forwarded, expected) in cases {
            let list = trusted.iter().map(ToString::to_string).collect();
            let app = app(up().trust_proxy(TrustProxy::Addresses(list)));
            let answer = send(&app, from(connection, forwarded)).await.json();
            if answer["ip"] != *expected {
                faults.push(format!(
                    "{trusted:?} {connection} {forwarded:?}: {answer}, not {expected}"
                ));
            }
        }
        assert!(faults.is_empty(), "{faults:#?}");
    });
}

// without the connection nobody knows who wrote the header
#[test]
fn client_ip_is_none_without_the_address_of_the_connection() {
    run("silent", async {
        let mut request = from("192.0.2.1", &["203.0.113.7"]);
        request.extensions_mut().remove::<ConnectInfo<SocketAddr>>();
        let answer = send(&app(up()), request).await;
        assert_eq!(answer.json(), json!({ "ip": null }));
    });
}

#[test]
fn a_real_connection_gives_its_address() {
    run("silent", async {
        let address = serve(app(up())).await;
        let start = "GET /ip HTTP/1.1\r\nHost: bar\r\nConnection: close\r\n";
        let answer = ask(address, format!("{start}\r\n").as_bytes()).await;
        assert!(answer.ends_with(r#"{"ip":"127.0.0.1"}"#), "{answer}");
        let forwarded = format!("{start}X-Forwarded-For: 203.0.113.7\r\n\r\n");
        let answer = ask(address, forwarded.as_bytes()).await;
        assert!(answer.ends_with(r#"{"ip":"203.0.113.7"}"#), "{answer}");
    });
}

/// Options whose database answers.
fn up() -> ServiceOptions {
    ServiceOptions::new(|| async { true })
}

fn failing_ping() -> Result<(), &'static str> {
    Err("down")
}

fn app(options: ServiceOptions) -> Router {
    let inner = Router::new().route("/thing", get(|| async { "inner" }));
    let allow = [("allow", "GET")];
    let own = put(async move || (StatusCode::METHOD_NOT_ALLOWED, allow))
        .options(async move || (StatusCode::NO_CONTENT, allow));
    let routes = Router::new()
        .route("/own", own)
        .route("/boom", get(boom))
        .route("/crash", get(crash))
        .route("/ip", get(ip))
        .route("/hook", post(hook))
        .nest("/v2/inner", inner);
    create_service(options, routes)
}

async fn boom() -> AppError {
    AppError::new(ErrorCode::Forbidden, "Not allowed")
}

async fn crash() -> AppError {
    AppError::internal("secret SQL detail".into())
}

async fn ip(extensions: Extensions) -> Json<Value> {
    Json(json!({ "ip": client_ip(&extensions) }))
}

async fn hook(extensions: Extensions, JsonBody(parsed): JsonBody<Value>) -> Json<Value> {
    Json(json!({ "raw": raw_body(&extensions), "parsed": parsed }))
}

/// The sample service: its database and its bus are pools.
fn sample(pool: &MySqlPool, bus: &MySqlPool) -> Router {
    let (database, bus, for_route) = (pool.clone(), bus.clone(), pool.clone());
    let options = ServiceOptions::new(move || answers(database.clone()))
        .ping_bus(move || answers(bus.clone()));
    let ping = move || async move {
        sqlx::query("SELECT 1").execute(&for_route).await?;
        Ok::<_, AppError>(Json(json!({ "status": "pong" })))
    };
    create_service(options, Router::new().route("/v1/ping", get(ping)))
}

async fn answers(pool: MySqlPool) -> bool {
    sqlx::query("SELECT 1").execute(&pool).await.is_ok()
}

/// A request for /ip over a connection from this address, with these X-Forwarded-For headers.
fn from(connection: &str, forwarded: &[&str]) -> Request {
    let mut request = bare("GET", "/ip");
    for value in forwarded {
        // `\u{ff}` stands for a byte that is not UTF-8.
        let value = if *value == "\u{ff}" {
            HeaderValue::from_bytes(b"\xff")
        } else {
            HeaderValue::from_str(value)
        };
        let value = value.expect("the header is valid");
        request.headers_mut().append("x-forwarded-for", value);
    }
    let address = connection.parse().expect("this is an address");
    let connection = ConnectInfo(SocketAddr::new(address, 4711));
    request.extensions_mut().insert(connection);
    request
}

fn assert_health(answer: &Answer, status: u16, text: &str) {
    assert_eq!(answer.status, status);
    assert_eq!(answer.json(), json!({ "status": text }));
}

fn assert_error(answer: &Answer, status: u16, code: &str, message: &str) {
    assert_eq!(answer.status, status);
    assert_eq!(answer.json(), error(code, message));
}
