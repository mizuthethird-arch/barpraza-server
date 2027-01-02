//! The store in memory and the layer. Each test pauses the clock of tokio and moves it by hand.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::Router;
use axum::body::Body;
use axum::extract::Query;
use axum::http::{HeaderValue, StatusCode};
use axum::routing::post as on_post;
use kernel::AppError;
use kernel::db::DbFuture;
use kernel::error::ErrorCode;
use kernel::http::limits::{
    Hit, LimitKey, LimitStore, MemoryStore, RateLimit, by_address, by_body_field, by_header,
    limit_key,
};
use kernel::http::{JsonBody, rate_limit, rate_limit_failures};
use kernel::workers::lock;
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::time::advance;

use crate::http_tools::{Answer, bare, error, send};
use crate::limit_tools::{post, request, service};

const SECOND: Duration = Duration::from_secs(1);
const MINUTE: Duration = Duration::from_secs(60);
const HOUR: Duration = Duration::from_secs(3_600);

#[derive(Deserialize)]
struct Wanted {
    status: Option<u16>,
}

/// Answers with the status of the query `?status=`, without it with 202.
async fn route(Query(wanted): Query<Wanted>) -> StatusCode {
    StatusCode::from_u16(wanted.status.unwrap_or(202)).expect("the status is valid")
}

#[derive(Deserialize)]
struct SignIn {
    email: String,
    password: String,
}

/// Knows nobody: answers 401 with the values that it got.
async fn sign_in(JsonBody(body): JsonBody<SignIn>) -> (StatusCode, String) {
    let SignIn { email, password } = body.expect("the body is JSON");
    (StatusCode::UNAUTHORIZED, format!("{email} {password}"))
}

/// Two sign-ins for one account and for two accounts. serde reads the struct from a list too, in
/// the order of its fields.
const SIGN_INS_AS_LISTS: [[&str; 2]; 2] = [
    [
        r#"["ana@example.com","one"]"#,
        r#"["ana@example.com","two"]"#,
    ],
    [
        r#"["ana@example.com","one"]"#,
        r#"["luis@example.com","two"]"#,
    ],
];

/// Sends each JSON text to `sign_in` behind this limit. Gives the status, and for a 401 also the
/// values that the route got.
async fn sign_ins(limit: RateLimit, bodies: &[&'static str]) -> Vec<String> {
    let app = service(Router::new().route("/x", on_post(sign_in).layer(limit)));
    let mut answers = Vec::new();
    for body in bodies {
        let mut request = request("/x", Some("10.0.0.1"), &json!({}));
        *request.body_mut() = Body::from(*body);
        let answer = send(&app, request).await;
        answers.push(match answer.status {
            401 => format!("401 {}", answer.text),
            status => status.to_string(),
        });
    }
    answers
}

/// A service with this limit on `/x`.
fn app_with(limit: RateLimit) -> Router {
    service(Router::new().route("/x", on_post(route).layer(limit)))
}

fn memory() -> Arc<MemoryStore> {
    Arc::new(MemoryStore::new())
}

/// A request to `/x` from one address, without a field in its body.
async fn post_x(app: &Router) -> Answer {
    post(app, "/x", "10.0.0.1", &json!({})).await
}

fn retry_after(answer: &Answer) -> &str {
    let header = answer.headers.get("retry-after");
    header.map_or("none", |value| value.to_str().expect("it is ASCII"))
}

async fn hit(store: &MemoryStore, key: &str, window: Duration) -> (u32, Duration) {
    let hit = store.hit(key, window).await.expect("the hit counts");
    (hit.count, hit.resets_in)
}

#[tokio::test(start_paused = true)]
async fn t037_memory_store_counts_hits_per_key_and_resets_after_the_window() {
    let store = MemoryStore::new();
    let ms = Duration::from_millis;
    assert_eq!(hit(&store, "a", SECOND).await, (1, SECOND));
    advance(ms(400)).await;
    assert_eq!(hit(&store, "a", SECOND).await, (2, ms(600)));
    assert_eq!(hit(&store, "b", SECOND).await, (1, SECOND));
    advance(ms(599)).await;
    assert_eq!(hit(&store, "a", SECOND).await, (3, ms(1)), "the last ms");
    advance(ms(1)).await;
    assert_eq!(hit(&store, "a", SECOND).await, (1, SECOND), "a new window");

    advance(ms(100)).await;
    store.undo("a").await.expect("the undo works");
    let after_undo = hit(&store, "a", SECOND).await;
    assert_eq!(after_undo, (1, ms(900)), "an undo keeps the window");
    for _ in 0..3 {
        store.undo("a").await.expect("the undo works");
        store.undo("missing").await.expect("the undo works");
    }
    let under_zero = hit(&store, "a", SECOND).await;
    assert_eq!(under_zero, (1, ms(900)), "an undo never goes under 0");
    assert_eq!(hit(&store, "missing", SECOND).await, (1, SECOND));

    // Old windows go away inside of a hit, once 60 s have passed since the last time.
    let store = MemoryStore::new();
    hit(&store, "short", SECOND).await;
    hit(&store, "long", HOUR).await;
    advance(MINUTE - ms(1)).await;
    hit(&store, "early", HOUR).await;
    assert_eq!(sorted(store.keys()), ["early", "long", "short"]);
    advance(ms(1)).await;
    hit(&store, "late", HOUR).await;
    assert_eq!(sorted(store.keys()), ["early", "late", "long"]);
    assert_eq!(hit(&store, "long", HOUR).await.0, 2, "a window that runs");

    let without_runtime = std::thread::spawn(MemoryStore::new).join();
    assert!(without_runtime.is_ok(), "new() needs no runtime");
}

fn sorted(mut keys: Vec<String>) -> Vec<String> {
    keys.sort();
    keys
}

#[tokio::test(start_paused = true)]
async fn t037_ratelimit_lets_the_limit_through_and_answers_the_next_one_with_429_rate_limited_and_retry_after()
 {
    let app = app_with(rate_limit(memory(), by_address("ip"), 2, MINUTE));
    assert_eq!(post_x(&app).await.status, 202);
    assert_eq!(post_x(&app).await.status, 202);

    let refused = post_x(&app).await;
    assert_eq!(refused.status, 429);
    assert_eq!(retry_after(&refused), "60");
    let text = "Too many requests. Try again later.";
    assert_eq!(refused.json(), error("rate_limited", text));

    // Rounded up: who comes back after that time is let in.
    advance(Duration::from_millis(58_999)).await;
    assert_eq!(retry_after(&post_x(&app).await), "2");
    advance(Duration::from_millis(1)).await;
    assert_eq!(retry_after(&post_x(&app).await), "1");
    advance(Duration::from_millis(999)).await;
    assert_eq!(retry_after(&post_x(&app).await), "1");
    advance(Duration::from_millis(1)).await;
    let statuses = [post_x(&app).await, post_x(&app).await, post_x(&app).await];
    let statuses = statuses.map(|answer| answer.status);
    assert_eq!(statuses, [202, 202, 429], "the next window");

    let closed = app_with(rate_limit(memory(), by_address("ip"), 0, MINUTE));
    assert_eq!(post_x(&closed).await.status, 429, "a limit of 0");
}

#[tokio::test(start_paused = true)]
async fn t037_ratelimit_keys_by_the_client_ip_behind_one_trusted_proxy() {
    let store = memory();
    let limited = |name: &str| {
        let limit = rate_limit(store.clone(), by_address(name), 1, MINUTE);
        on_post(route).layer(limit)
    };
    let routes = Router::new()
        .route("/x", limited("ip"))
        .route("/same-name", limited("ip"))
        .route("/other-name", limited("other"));
    let app = service(routes);
    let rows = [
        ("/x", Some("10.0.0.1"), 202),
        ("/x", Some("10.0.0.2"), 202),
        ("/x", Some("10.0.0.1"), 429),
        ("/x", Some("::ffff:10.0.0.1"), 429),
        // One home has a whole /64 of IPv6.
        ("/x", Some("2001:db8:0:1::1"), 202),
        ("/x", Some("2001:db8:0:1:ffff:ffff:ffff:ffff"), 429),
        ("/x", Some("2001:db8:0:2::1"), 202),
        ("/x", Some("2001:db8:1:1::1"), 202),
        // All requests without an address count together: the limit is never open.
        ("/x", None, 202),
        ("/x", None, 429),
        ("/same-name", Some("10.0.0.1"), 429),
        ("/other-name", Some("10.0.0.1"), 202),
    ];

    let mut faults = Vec::new();
    for (number, (path, address, expected)) in rows.into_iter().enumerate() {
        let answer = send(&app, request(path, address, &json!({}))).await;
        if answer.status != expected {
            let status = answer.status;
            faults.push(format!("row {number}, {path} {address:?}: {status}"));
        }
    }
    assert!(faults.is_empty(), "{faults:#?}");
}

#[tokio::test(start_paused = true)]
async fn t037_ratelimit_keys_by_a_body_field_lower_cased_and_trimmed_and_skips_the_rule_when_the_field_is_missing()
 {
    let limit = rate_limit(memory(), by_body_field("email", "email"), 1, MINUTE);
    let app = app_with(limit);
    let rows = [
        (json!({ "email": "Ana@Example.com " }), 202),
        (json!({ "email": "ana@example.com" }), 429),
        (json!({ "email": "\t ANA@EXAMPLE.COM\n" }), 429),
        (json!({ "email": "luis@example.com" }), 202),
        (json!({ "email": "ÁNGEL@example.com" }), 202),
        (json!({ "email": "ángel@example.com" }), 429),
        // An empty text counts like any other.
        (json!({ "email": " " }), 202),
        (json!({ "email": " " }), 429),
        // No rule, however often they come.
        (json!({}), 202),
        (json!({}), 202),
        (json!({ "email": 42 }), 202),
        (json!({ "email": 42 }), 202),
        (json!({ "email": null }), 202),
        (json!({ "email": null }), 202),
        (json!({ "email": ["ana@example.com"] }), 202),
        (json!({ "data": { "email": "ana@example.com" } }), 202),
        // A list counts, together with all other lists.
        (json!(["email"]), 202),
        (json!(["another"]), 429),
    ];
    let mut faults = Vec::new();
    for (number, (body, expected)) in rows.into_iter().enumerate() {
        let status = post(&app, "/x", "10.0.0.1", &body).await.status;
        if status != expected {
            faults.push(format!("row {number}, {body}: {status}"));
        }
    }
    for _ in 0..2 {
        let without_body = bare("POST", "/x");
        if send(&app, without_body).await.status != 202 {
            faults.push("a request without a body".to_string());
        }
    }

    // A list counts under one common value, whatever stands in it.
    let email = || by_body_field("email", "email");
    for bodies in SIGN_INS_AS_LISTS {
        let found = sign_ins(rate_limit(memory(), email(), 1, MINUTE), &bodies).await;
        if found != ["401 ana@example.com one", "429"] {
            faults.push(format!("lists {bodies:?}: {found:?}"));
        }
    }

    // The rule counts the e-mail that the route gets: the last one of a doubled key, and the one
    // behind a key that is written with an escape.
    let doubled = [
        r#"{"email":"a@example.com","email":"ana@example.com","password":"one"}"#,
        r#"{"email":"ana@example.com","password":"two"}"#,
        r#"{"email":"a@example.com","password":"three"}"#,
    ];
    let found = sign_ins(rate_limit(memory(), email(), 1, MINUTE), &doubled).await;
    if found != ["401 ana@example.com one", "429", "401 a@example.com three"] {
        faults.push(format!("a doubled key: {found:?}"));
    }
    let escaped = [
        r#"{"\u0065mail":"ana@example.com","password":"one"}"#,
        r#"{"email":"ana@example.com","password":"two"}"#,
    ];
    let found = sign_ins(rate_limit(memory(), email(), 1, MINUTE), &escaped).await;
    if found != ["401 ana@example.com one", "429"] {
        faults.push(format!("a key with an escape: {found:?}"));
    }

    // A header and a value that the module makes count by themselves too, and without a value the
    // rule does not count the request.
    let by_path = LimitKey::new(format!("path{}", 1), |request| {
        request.uri().query().map(str::to_string)
    });
    let limits = [
        ("header", by_header("device", "X-Device")),
        ("own value", by_path),
    ];
    for (name, key) in limits {
        let app = app_with(rate_limit(memory(), key, 1, MINUTE));
        let mut statuses = Vec::new();
        for value in ["a=1", "a=2", "a=1", "", ""] {
            let path = ["/x?", value].concat();
            let path = path.trim_end_matches('?');
            let mut request = request(path, Some("10.0.0.1"), &json!({}));
            if !value.is_empty() {
                let header = value.parse().expect("the value is ASCII");
                request.headers_mut().insert("x-device", header);
            }
            statuses.push(send(&app, request).await.status);
        }
        if statuses != [202, 202, 429, 202, 202] {
            faults.push(format!("{name}: {statuses:?}"));
        }
    }

    // A header that is no text counts by its bytes: nobody switches the rule off with it.
    let app = app_with(rate_limit(
        memory(),
        by_header("device", "X-Device"),
        1,
        MINUTE,
    ));
    let mut statuses = Vec::new();
    for bytes in [b"\xff", b"\xff", b"\xfe"] {
        let mut request = request("/x", Some("10.0.0.1"), &json!({}));
        let header = HeaderValue::from_bytes(bytes).expect("a header can hold it");
        request.headers_mut().insert("x-device", header);
        statuses.push(send(&app, request).await.status);
    }
    if statuses != [202, 429, 202] {
        faults.push(format!("a header that is no text: {statuses:?}"));
    }
    assert!(faults.is_empty(), "{faults:#?}");
}

#[tokio::test(start_paused = true)]
async fn t037_ratelimit_rejects_when_any_rule_is_over_with_the_longest_wait_in_retry_after() {
    let body = json!({ "email": "ana@example.com" });
    let email = || by_body_field("email", "email");
    let ten_seconds = SECOND * 10;

    let limit = rate_limit(memory(), by_address("ip"), 5, ten_seconds);
    let app = app_with(limit.and(email(), 1, HOUR));
    assert_eq!(post(&app, "/x", "10.0.0.1", &body).await.status, 202);
    advance(Duration::from_millis(500)).await;
    let refused = post(&app, "/x", "10.0.0.1", &body).await;
    assert_eq!(refused.status, 429);
    assert_eq!(retry_after(&refused), "3600");

    // All rules count, also those behind one that is over: so the third request is over both.
    let short_first = rate_limit(memory(), by_address("ip"), 1, ten_seconds);
    let long_first = rate_limit(memory(), email(), 2, HOUR);
    let limits = [
        ("short first", short_first.and(email(), 2, HOUR)),
        (
            "long first",
            long_first.and(by_address("ip"), 1, ten_seconds),
        ),
    ];
    for (name, limit) in limits {
        let app = app_with(limit);
        let mut answers = Vec::new();
        for _ in 0..3 {
            let answer = post(&app, "/x", "10.0.0.1", &body).await;
            answers.push((answer.status, retry_after(&answer).to_string()));
        }
        let expected = [(202, "none"), (429, "10"), (429, "3600")];
        let expected = expected.map(|(status, wait)| (status, wait.to_string()));
        assert_eq!(answers, expected, "{name}");
    }
}

type HitAnswer = fn() -> Result<Hit, AppError>;

/// Notes the keys of the hits and of the undos. `hit` and `undo` are what it answers.
struct StandIn {
    keys: Mutex<Vec<String>>,
    hit: HitAnswer,
    undo: fn() -> Result<(), AppError>,
}

impl StandIn {
    fn new(hit: HitAnswer, undo: fn() -> Result<(), AppError>) -> Arc<Self> {
        let keys = Mutex::default();
        Arc::new(Self { keys, hit, undo })
    }
}

impl LimitStore for StandIn {
    fn hit<'a>(&'a self, key: &'a str, _window: Duration) -> DbFuture<'a, Hit> {
        lock(&self.keys).push(format!("hit {key}"));
        Box::pin(async { (self.hit)() })
    }

    fn undo<'a>(&'a self, key: &'a str) -> DbFuture<'a, ()> {
        lock(&self.keys).push(format!("undo {key}"));
        Box::pin(async { (self.undo)() })
    }
}

fn first_hit() -> Result<Hit, AppError> {
    let resets_in = Duration::from_millis(1);
    Ok(Hit {
        count: 1,
        resets_in,
    })
}

fn is_down() -> AppError {
    AppError::internal("the store is down".into())
}

#[tokio::test(start_paused = true)]
async fn t037_ratelimit_stores_hashes_never_the_raw_ip_or_email() {
    let store = memory();
    let limit = rate_limit(store.clone(), by_address("ip"), 5, MINUTE)
        .and(by_body_field("email", "email"), 5, MINUTE)
        .and(by_header("device", "X-Forwarded-For"), 5, MINUTE);
    let body = json!({ "email": "Ana@example.com" });
    post(&app_with(limit), "/x", "10.0.0.9", &body).await;

    let keys = store.keys();
    assert_eq!(keys.len(), 3, "one key for each rule: {keys:?}");
    let is_hash = |key: &String| {
        let mut letters = key.bytes();
        key.len() == 64 && letters.all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
    };
    assert!(keys.iter().all(is_hash), "{keys:?}");
    // A module that counts by hand finds the same key.
    assert!(keys.contains(&limit_key("email", "ana@example.com")));
    assert!(keys.contains(&limit_key("device", "10.0.0.9")));

    // The name ends where it ends, also when it holds a separator.
    let pairs = [
        ("ab", "c"),
        ("cd", "c"),
        ("a", "bc"),
        ("", "abc"),
        ("a:b", "c"),
        ("a", "b:c"),
    ];
    let mut hashes: Vec<String> = pairs.map(|(name, value)| limit_key(name, value)).into();
    assert!(hashes.iter().all(is_hash), "{hashes:?}");
    hashes.sort();
    hashes.dedup();
    assert_eq!(hashes.len(), pairs.len(), "two pairs share a key");
}

/// Sends one request for each status and gives what the service answers.
async fn statuses(app: &Router, wanted: &[u16]) -> Vec<u16> {
    let mut statuses = Vec::new();
    for status in wanted {
        let path = format!("/x?status={status}");
        statuses.push(post(app, &path, "10.0.0.1", &json!({})).await.status);
    }
    statuses
}

#[tokio::test(start_paused = true)]
async fn t037_ratelimit_with_failuresonly_counts_only_answers_of_400_and_above() {
    let store = memory();
    let limit = rate_limit_failures(store.clone(), by_address("ip"), 2, MINUTE);
    let app = app_with(limit);
    let wanted = [202, 202, 202, 202, 202, 401, 401, 202];
    let expected = [202, 202, 202, 202, 202, 401, 401, 429];
    assert_eq!(statuses(&app, &wanted).await, expected);

    // A refused request counts too and is not taken back: 2 failures, 4 refused, and this hit.
    assert_eq!(statuses(&app, &[202; 3]).await, [429; 3]);
    let count = hit(&store, &store.keys()[0], MINUTE).await.0;
    assert_eq!(count, 7, "the count after the refused requests");

    for failure in [400, 404, 422, 500, 503] {
        let app = app_with(rate_limit_failures(memory(), by_address("ip"), 1, MINUTE));
        let wanted = [200, 302, 399, failure, 202];
        let expected = [200, 302, 399, failure, 429];
        assert_eq!(statuses(&app, &wanted).await, expected, "{failure}");
    }

    // Failures whose body is a list count under one common value.
    let mut found = Vec::new();
    for bodies in SIGN_INS_AS_LISTS {
        let limit = rate_limit_failures(memory(), by_body_field("email", "email"), 1, MINUTE);
        found.push(sign_ins(limit, &bodies).await);
    }
    let expected = ["401 ana@example.com one", "429"];
    assert_eq!(found, [expected; 2], "lists for one and for two accounts");

    // Beside a rule that counts everything: a good answer takes back only the hit of its own rule.
    let (all, failures) = (by_address("all"), by_address("failures"));
    let first_all = rate_limit(memory(), all, 3, MINUTE).and_failures(failures, 1, MINUTE);
    let (all, failures) = (by_address("all"), by_address("failures"));
    let last_all = rate_limit_failures(memory(), failures, 1, MINUTE).and(all, 3, MINUTE);
    for (name, limit) in [("first", first_all), ("last", last_all)] {
        let found = statuses(&app_with(limit), &[202; 4]).await;
        assert_eq!(
            found,
            [202, 202, 202, 429],
            "the rule for all stands {name}"
        );
    }

    // Two rules for failures: a good answer takes back the hit of each one.
    let (a, b) = (limit_key("a", "10.0.0.1"), limit_key("b", "10.0.0.1"));
    let store = memory();
    let limit = rate_limit_failures(store.clone(), by_address("a"), 9, MINUTE);
    let limit = limit.and_failures(by_address("b"), 9, MINUTE);
    assert_eq!(statuses(&app_with(limit), &[200]).await, [200]);
    let next = [
        hit(&store, &a, MINUTE).await.0,
        hit(&store, &b, MINUTE).await.0,
    ];
    assert_eq!(next, [1, 1], "the next hit of each rule");

    // A request that another rule refuses is not taken back either.
    let store = memory();
    let limit = rate_limit_failures(store.clone(), by_address("a"), 9, MINUTE);
    let app = app_with(limit.and(by_address("b"), 1, MINUTE));
    assert_eq!(statuses(&app, &[200; 3]).await, [200, 429, 429]);
    let next = hit(&store, &a, MINUTE).await.0;
    assert_eq!(next, 3, "the next hit after two that rule b refused");
}

#[tokio::test(start_paused = true)]
async fn t037_ratelimit_ignores_a_store_failure_while_undoing_a_success() {
    let store = StandIn::new(first_hit, || Err(is_down()));
    let limit = rate_limit_failures(store.clone(), by_address("ip"), 1, SECOND);
    let limit = limit.and_failures(by_address("second"), 1, SECOND);
    assert_eq!(post_x(&app_with(limit)).await.status, 202);

    let calls = lock(&store.keys).clone();
    let undone = calls.iter().filter(|call| call.starts_with("undo")).count();
    assert_eq!(undone, 2, "each rule is taken back: {calls:?}");
}

#[tokio::test(start_paused = true)]
async fn t037_ratelimit_passes_a_store_failure_to_the_error_handler() {
    let is_busy = || Err(AppError::new(ErrorCode::Unavailable, "Service unavailable"));
    let internal = error("internal", "Internal server error");
    let unavailable = error("unavailable", "Service unavailable");
    let rows: [(HitAnswer, u16, Value); 2] = [
        (|| Err(is_down()), 500, internal),
        (is_busy, 503, unavailable),
    ];
    for (hit, status, body) in rows {
        let has_run = Arc::new(Mutex::new(false));
        let note = has_run.clone();
        let store = StandIn::new(hit, || Ok(()));
        let route = on_post(async move || *lock(&note) = true);
        let route = route.layer(rate_limit(store, by_address("ip"), 1, SECOND));

        let answer = post_x(&service(Router::new().route("/x", route))).await;
        assert_eq!((answer.status, answer.json()), (status, body));
        assert!(!*lock(&has_run), "{status}: the route runs without a count");
    }
}
