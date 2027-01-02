//! A repeated request with the same Idempotency-Key, on a real MySQL.

#[allow(dead_code)] // Each test program uses only a part of these.
mod common;
#[allow(dead_code)]
mod http_tools;

use std::collections::HashMap;
use std::net::SocketAddr;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

use axum::Router;
use axum::body::Body;
use axum::extract::{Request, State};
use axum::http::HeaderMap;
use axum::response::IntoResponse;
use axum::routing::post;
use common::{TestDb, database, texts};
use http_tools::{ask, error, run, send, serve};
use kernel::AppError;
use kernel::db::{DbPool, Tx, create_pool};
use kernel::error::ErrorCode;
use kernel::events::after_commit;
use kernel::http::idempotency::{Answer, check_key, idempotency_key, idempotent};
use kernel::http::{JsonBody, ServiceOptions, create_service};
use kernel::migrate::run_migrations;
use serde::ser::{Error, Serialize, Serializer};
use serde_json::{Value, json};
use sqlx::MySqlPool;
use sqlx::mysql::MySqlPoolOptions;
use tokio::io::AsyncWriteExt;
use tokio::net::TcpStream;
use tokio::sync::{Barrier, Notify};
use tokio::time::{Instant, sleep, timeout};

const MIGRATIONS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/migrations");
const THINGS: &str = "SELECT name FROM things ORDER BY name";
const KEYS: &str = "SELECT CONCAT(scope, ' ', `key`) FROM idempotency_keys ORDER BY scope, `key`";
const KEY_TEXT: &str = "Idempotency-Key header is required (1 to 100 characters)";
const SECRET: &str = "leak-me";
const REUSED_TEXT: &str = "This Idempotency-Key was used with a different request";

/// A module with its tables, and how often its work has run.
#[derive(Clone)]
struct Bar {
    pool: DbPool,
    runs: Arc<AtomicU32>,
}

impl Bar {
    async fn new(db: &TestDb) -> Self {
        let pool = create_pool(&db.config(8));
        run_migrations(&pool, Path::new(MIGRATIONS))
            .await
            .expect("the migrations of the kernel run");
        common::run(
            &pool,
            "CREATE TABLE things (id INT AUTO_INCREMENT PRIMARY KEY, name VARCHAR(50) NOT NULL)",
        )
        .await;
        let runs = Arc::default();
        Self { pool, runs }
    }

    fn runs(&self) -> u32 {
        self.runs.load(Ordering::SeqCst)
    }

    fn next_run(&self) -> u32 {
        self.runs.fetch_add(1, Ordering::SeqCst) + 1
    }

    fn app(&self) -> Router {
        let routes = Router::new()
            .route("/things", post(add_thing))
            .route("/ping-once", post(ping_once))
            .route("/fail", post(fail))
            .with_state(self.clone());
        create_service(ServiceOptions::new(|| async { true }), routes)
    }

    /// One call without a route. Its work adds a thing and answers with the number of its run.
    async fn call(
        &self,
        scope: &str,
        key: &str,
        body: &impl serde::Serialize,
    ) -> Result<Answer, AppError> {
        idempotent(&self.pool, scope, Some(key), body, |tx| {
            let run = self.next_run();
            Box::pin(async move {
                insert(tx, "called").await?;
                Ok(answer(201, json!({ "run": run })))
            })
        })
        .await
    }
}

fn answer(status: u16, body: Value) -> Answer {
    Answer { status, body }
}

async fn insert(tx: &mut Tx<'_>, name: &str) -> Result<(), AppError> {
    let insert = sqlx::query("INSERT INTO things (name) VALUES (?)").bind(name);
    insert.execute(&mut **tx).await?;
    Ok(())
}

async fn add_thing(
    State(bar): State<Bar>,
    headers: HeaderMap,
    JsonBody(body): JsonBody<Value>,
) -> Result<Answer, AppError> {
    let body = body.unwrap_or_default();
    let name = body["name"].as_str().unwrap_or("no name");
    let key = idempotency_key(&headers);
    idempotent(&bar.pool, "things.create", key, &body, |tx| {
        let run = bar.next_run();
        // `name` is borrowed from the body: the work may use what its caller owns.
        Box::pin(async move {
            sleep(Duration::from_millis(10)).await;
            insert(tx, name).await?;
            Ok(answer(201, json!({ "name": name, "run": run })))
        })
    })
    .await
}

async fn ping_once(
    State(bar): State<Bar>,
    headers: HeaderMap,
    JsonBody(body): JsonBody<Value>,
) -> Result<Answer, AppError> {
    let key = idempotency_key(&headers);
    idempotent(&bar.pool, "things.ping", key, &body, |_| {
        bar.next_run();
        Box::pin(async { Ok(answer(200, json!({ "ok": true }))) })
    })
    .await
}

async fn fail(State(bar): State<Bar>, headers: HeaderMap) -> Result<Answer, AppError> {
    let key = idempotency_key(&headers);
    idempotent(&bar.pool, "things.fail", key, &(), |tx| {
        Box::pin(async move {
            insert(tx, "lost").await?;
            Err(AppError::internal("boom".into()))
        })
    })
    .await
}

fn request(path: &str, key: &str, body: &Value) -> Request {
    Request::post(path)
        .header("Content-Type", "application/json")
        .header("Idempotency-Key", key)
        .body(Body::from(body.to_string()))
        .expect("the request is valid")
}

async fn send_thing(app: &Router, key: &str, body: &Value) -> http_tools::Answer {
    send(app, request("/things", key, body)).await
}

/// Runs a test with a database of its own.
fn with_bar(test: &str, body: impl AsyncFnOnce(Bar, TestDb)) -> Vec<Value> {
    run("warn", async {
        let db = database(file!(), test).await;
        body(Bar::new(&db).await, db).await;
    })
}

/// A value whose error tells what stands in it.
struct NoJson;

impl Serialize for NoJson {
    fn serialize<S: Serializer>(&self, _: S) -> Result<S::Ok, S::Error> {
        Err(S::Error::custom(SECRET))
    }
}

#[test]
fn idempotent_runs_the_handler_once_and_stores_the_response() {
    with_bar("runs_once", async |bar, _| {
        let first = send_thing(&bar.app(), "k1", &json!({ "name": "a" })).await;
        assert_eq!(first.status, 201);
        assert_eq!(first.json(), json!({ "name": "a", "run": 1 }));

        assert_eq!(texts(&bar.pool, KEYS).await, ["things.create k1"]);
        assert_eq!(texts(&bar.pool, THINGS).await, ["a"]);
        let stored = "SELECT CAST(response AS CHAR) FROM idempotency_keys";
        let stored = &texts(&bar.pool, stored).await[0];
        let stored: Answer = serde_json::from_str(stored).expect("an Answer is stored");
        assert_eq!(stored, answer(201, json!({ "name": "a", "run": 1 })));
        let form = "SELECT CONCAT(request_hash REGEXP '^[0-9a-f]{64}$', ' ',
                    TIMESTAMPDIFF(MINUTE, NOW(3), expires_at) BETWEEN 1438 AND 1440)
                    FROM idempotency_keys";
        let form = texts(&bar.pool, form).await;
        assert_eq!(form, ["1 1"], "a hash, and an end in 24 h");
    });
}

#[test]
fn idempotent_replays_the_stored_status_and_body_for_the_same_key_and_body() {
    with_bar("replays", async |bar, _| {
        let app = bar.app();
        send_thing(&app, "k1", &json!({ "name": "a" })).await;
        let second = send_thing(&app, "k1", &json!({ "name": "a" })).await;
        assert_eq!(second.status, 201);
        assert_eq!(second.json(), json!({ "name": "a", "run": 1 }));
        assert_eq!(bar.runs(), 1);
        assert_eq!(texts(&bar.pool, THINGS).await, ["a"]);

        // Each HashMap has an order of its own.
        for _ in 0..3 {
            let body: HashMap<String, u32> = (0..50).map(|n| (format!("field {n}"), n)).collect();
            let found = bar.call("a map", "k1", &body).await;
            let found = found.expect("the same body");
            assert_eq!(found, answer(201, json!({ "run": 2 })), "another order");
        }

        // A stored answer that is not in our form is an error, and the work does not run again.
        bar.call("broken", "k1", &()).await.expect("it is stored");
        let before = bar.runs();
        for stored in ["NULL", "'{}'", "'[1]'"] {
            let update = "UPDATE idempotency_keys SET response = ";
            let update = format!("{update}{stored} WHERE scope = 'broken'");
            common::run(&bar.pool, &update).await;
            let found = bar.call("broken", "k1", &()).await;
            let code = found.as_ref().err().map(|error| error.code);
            assert_eq!(code, Some(ErrorCode::Internal), "{stored}: {found:?}");
            assert_eq!(bar.runs(), before, "{stored}: the work ran again");
        }

        // A body that cannot become JSON is an error too, and it does not hold the text of serde.
        let found = bar.call("no json", "k1", &NoJson).await;
        let error = found.expect_err("the body is no JSON");
        assert_eq!(error.code, ErrorCode::Internal);
        assert_eq!(bar.runs(), before, "no JSON: the work ran");
        // This text holds the message and the cause.
        let text = format!("{error:?}");
        assert!(!text.contains(SECRET), "{text}");

        // 204 has no body, and what `after_commit` starts belongs to the first call only.
        let told = Arc::new(AtomicU32::new(0));
        for call in ["first", "second"] {
            let found = idempotent(&bar.pool, "nothing", Some("k1"), &(), |tx| {
                let told = told.clone();
                Box::pin(async move {
                    after_commit(tx, async move {
                        told.fetch_add(1, Ordering::SeqCst);
                    });
                    Ok(answer(204, Value::Null))
                })
            })
            .await;
            let found = found.expect("the call succeeds").into_response();
            assert_eq!(found.status(), 204, "{call}");
            let bytes = axum::body::to_bytes(found.into_body(), 100).await;
            assert!(bytes.expect("it is read").is_empty(), "{call}");
        }
        sleep(Duration::from_millis(100)).await;
        assert_eq!(told.load(Ordering::SeqCst), 1, "after_commit");
    });
}

#[test]
fn idempotent_answers_422_idempotency_key_reused_when_the_same_key_comes_with_another_body() {
    with_bar("another_body", async |bar, _| {
        let app = bar.app();
        send_thing(&app, "k1", &json!({ "name": "a" })).await;
        let second = send_thing(&app, "k1", &json!({ "name": "b" })).await;
        assert_eq!(second.status, 422);
        let expected = error("idempotency_key_reused", REUSED_TEXT);
        assert_eq!(second.json(), expected);
        assert_eq!(texts(&bar.pool, THINGS).await, ["a"]);

        // MySQL takes each of these pairs as one key. The id of the last pair comes from the path.
        type Call = (&'static str, &'static str, Value);
        let pairs: [(&str, Call, Call); 5] = [
            ("case", ("s1", "k1", json!(1)), ("s1", "K1", json!(1))),
            ("accent", ("s2", "e", json!(1)), ("s2", "é", json!(1))),
            ("scope", ("s3", "k", json!(1)), ("S3", "k", json!(1))),
            ("empty", ("s4", "k", json!({})), ("s4", "k", json!(null))),
            (
                "path",
                ("s5", "k", json!([7, { "price": 1 }])),
                ("s5", "k", json!([8, { "price": 1 }])),
            ),
        ];
        let mut faults = Vec::new();
        for (name, first, second) in pairs {
            let before = bar.runs();
            let stored = bar.call(first.0, first.1, &first.2).await;
            let other = bar.call(second.0, second.1, &second.2).await;
            let code = other.as_ref().err().map(|error| error.code);
            if stored.is_err() || code != Some(ErrorCode::IdempotencyKeyReused) {
                faults.push(format!("{name}: {stored:?}, then {other:?}"));
            }
            if bar.runs() != before + 1 {
                faults.push(format!("{name}: {} runs", bar.runs() - before));
            }
        }
        assert!(faults.is_empty(), "{faults:#?}");
    });
}

#[test]
fn idempotent_runs_the_handler_once_when_two_calls_with_the_same_key_arrive_together() {
    with_bar("two_calls", async |bar, _| {
        let app = bar.app();
        let body = json!({ "name": "a" });
        let (a, b) = tokio::join!(send_thing(&app, "k1", &body), send_thing(&app, "k1", &body));
        assert_eq!(bar.runs(), 1);
        assert_eq!((a.status, b.status), (201, 201));
        assert_eq!(b.json(), a.json());
        assert_eq!(texts(&bar.pool, THINGS).await, ["a"]);
    });
}

#[test]
fn idempotent_keeps_keys_apart_by_scope() {
    with_bar("scopes", async |bar, db| {
        common::run(
            &bar.pool,
            "INSERT INTO idempotency_keys (`key`, scope, request_hash, response, expires_at)
             VALUES ('k1', 'other.scope', 'x', '{}', DATE_ADD(NOW(3), INTERVAL 1 DAY))",
        )
        .await;
        let first = send_thing(&bar.app(), "k1", &json!({ "name": "a" })).await;
        assert_eq!(first.status, 201);
        assert_eq!(bar.runs(), 1);

        // MySQL would cut a scope that is too long, and two people would share a key.
        let long = "é".repeat(100);
        let found = bar.call(&long, "k1", &()).await;
        assert!(found.is_ok(), "100 characters: {found:?}");
        let untouched = Bar {
            pool: create_pool(&db.config(1)),
            runs: Arc::default(),
        };
        for scope in [String::new(), format!("{long}é"), "s".repeat(101)] {
            let found = untouched.call(&scope, "k1", &()).await;
            let length = scope.chars().count();
            let code = found.expect_err("the scope is refused").code;
            assert_eq!(code, ErrorCode::Internal, "{length} characters");
        }
        assert_eq!(untouched.pool.size(), 0, "no statement has been sent");
        assert_eq!(untouched.runs(), 0);
    });
}

#[test]
fn idempotent_answers_400_bad_request_when_the_idempotency_key_header_is_missing() {
    with_bar("no_key", async |bar, _| {
        let app = bar.app();
        let refused = error("bad_request", KEY_TEXT);
        // Missing, empty, twice, and not visible ASCII.
        let rows: [&[&[u8]]; 5] = [&[], &[b""], &[b"k1", b"k1"], &[b"k1", b"k2"], &[b"k\xe9"]];
        for values in rows {
            let mut request = request("/things", "k1", &json!({ "name": "a" }));
            request.headers_mut().remove("idempotency-key");
            for value in values {
                let value = axum::http::HeaderValue::from_bytes(value);
                let value = value.expect("a header can hold it");
                request.headers_mut().append("idempotency-key", value);
            }
            let found = send(&app, request).await;
            assert_eq!(
                (found.status, found.json()),
                (400, refused.clone()),
                "{values:?}"
            );
        }
        assert_eq!(bar.runs(), 0);

        // A route without `check_key` of its own: `idempotent` checks the key before its body.
        let found = idempotent(&bar.pool, "s", None, &(), |_| {
            Box::pin(async { Ok(answer(200, Value::Null)) })
        });
        let found = found.await.expect_err("no key");
        assert_eq!(
            (found.code, found.message.as_str()),
            (ErrorCode::BadRequest, KEY_TEXT)
        );
    });
}

#[test]
fn idempotent_answers_400_bad_request_when_the_key_is_longer_than_100_characters() {
    with_bar("a_long_key", async |bar, _| {
        let app = bar.app();
        for (length, expected) in [(101, 400), (1_000, 400), (100, 201), (1, 201)] {
            let key = "k".repeat(length);
            let found = send_thing(&app, &key, &json!({ "name": "a" })).await;
            assert_eq!(found.status, expected, "{length} characters");
        }
        // Characters, not bytes, as in the column.
        let longest = "é".repeat(100);
        let found = check_key(Some(&longest));
        assert_eq!(found.expect("100 characters are allowed"), longest);
        for key in [None, Some(""), Some(format!("{longest}é").as_str())] {
            let found = check_key(key).expect_err("the key is refused");
            assert_eq!(found.code, ErrorCode::BadRequest, "{key:?}");
        }
    });
}

#[test]
fn idempotent_rolls_back_the_business_change_and_the_key_when_the_handler_throws() {
    with_bar("rolls_back", async |bar, _| {
        let failed = send(&bar.app(), request("/fail", "k1", &json!({}))).await;
        assert_eq!(failed.status, 500);
        assert!(texts(&bar.pool, THINGS).await.is_empty());
        assert!(texts(&bar.pool, KEYS).await.is_empty());

        // The first call fails while 4 others wait for it: one of them runs, and 3 get its answer.
        let call = async || match idempotent(&bar.pool, "waited", Some("k1"), &(), |tx| {
            let run = bar.next_run();
            Box::pin(async move {
                insert(tx, "waited").await?;
                sleep(Duration::from_millis(300)).await;
                if run == 1 {
                    return Err(AppError::new(ErrorCode::Locked, "the first one fails"));
                }
                Ok(answer(201, json!({ "run": run })))
            })
        })
        .await
        {
            Ok(answer) => answer.body.to_string(),
            Err(error) => error.code.as_str().to_string(),
        };
        let found = tokio::join!(call(), call(), call(), call(), call());
        let mut found = [found.0, found.1, found.2, found.3, found.4];
        found.sort();
        let stored = r#"{"run":2}"#;
        assert_eq!(found, ["locked", stored, stored, stored, stored]);
        assert_eq!(texts(&bar.pool, THINGS).await, ["waited"]);

        // After a deadlock the whole transaction runs again. 1205 is "too busy" and no second run.
        for (code, expected) in [(1213, "201 after 2 runs"), (1205, "503 after 1 runs")] {
            let runs = AtomicU32::new(0);
            let scope = format!("mysql {code}");
            let found = idempotent(&bar.pool, &scope, Some("k1"), &(), |tx| {
                let run = runs.fetch_add(1, Ordering::SeqCst) + 1;
                Box::pin(async move {
                    insert(tx, &format!("run {run}")).await?;
                    if run == 1 {
                        let signal = format!("SIGNAL SQLSTATE 'HY000' SET MYSQL_ERRNO = {code}");
                        let signal = sqlx::raw_sql(sqlx::AssertSqlSafe(signal));
                        signal.execute(&mut **tx).await?;
                    }
                    Ok(answer(201, Value::Null))
                })
            })
            .await;
            let status = found.into_response().status().as_u16();
            let runs = runs.load(Ordering::SeqCst);
            assert_eq!(format!("{status} after {runs} runs"), expected, "{code}");
        }
        assert_eq!(texts(&bar.pool, THINGS).await, ["run 2", "waited"]);
    });
}

#[test]
fn idempotent_runs_the_handler_again_when_the_stored_key_has_expired() {
    with_bar("expired", async |bar, _| {
        let app = bar.app();
        send_thing(&app, "k1", &json!({ "name": "a" })).await;
        let other = json!({ "name": "other" });
        send_thing(&app, "k2", &other).await;
        common::run(
            &bar.pool,
            "UPDATE idempotency_keys SET expires_at = DATE_SUB(NOW(3), INTERVAL 1 SECOND)",
        )
        .await;
        // Another body is allowed too: the old key is gone.
        let second = send_thing(&app, "k1", &json!({ "name": "b" })).await;
        assert_eq!(second.status, 201);
        assert_eq!(second.json(), json!({ "name": "b", "run": 3 }));
        assert_eq!(texts(&bar.pool, THINGS).await, ["a", "b", "other"]);
        let keys = texts(&bar.pool, KEYS).await;
        assert_eq!(keys.len(), 2, "only its own row goes away: {keys:?}");

        let third = send_thing(&app, "k1", &json!({ "name": "b" })).await;
        assert_eq!(third.json()["run"], 3, "the new answer is stored");
        // A key counts until its last second.
        common::run(
            &bar.pool,
            "UPDATE idempotency_keys SET expires_at = DATE_ADD(NOW(3), INTERVAL 20 SECOND)",
        )
        .await;
        assert_eq!(send_thing(&app, "k2", &other).await.json()["run"], 2);

        // Two calls that find the same old key: one of them runs, the other gets its answer.
        common::run(
            &bar.pool,
            "UPDATE idempotency_keys SET expires_at = DATE_SUB(NOW(3), INTERVAL 1 SECOND)",
        )
        .await;
        let (a, b) = tokio::join!(
            send_thing(&app, "k2", &other),
            send_thing(&app, "k2", &other)
        );
        assert_eq!((a.status, b.status), (201, 201));
        assert_eq!((&a.json()["run"], &b.json()["run"]), (&json!(4), &json!(4)));
    });
}

#[test]
fn idempotent_accepts_a_request_without_a_body() {
    with_bar("no_body", async |bar, _| {
        for call in ["first", "second"] {
            let request = Request::post("/ping-once").header("Idempotency-Key", "k1");
            let request = request.body(Body::empty()).expect("the request is valid");
            let found = send(&bar.app(), request).await;
            assert_eq!(found.status, 200, "{call}");
            assert_eq!(found.json(), json!({ "ok": true }), "{call}");
        }
        assert_eq!(bar.runs(), 1);
    });
}

/// The bytes of a call of `/things`.
fn bytes(key: &str) -> String {
    let body = r#"{"name":"a"}"#;
    let length = body.len();
    format!(
        "POST /things HTTP/1.1\r\nHost: bar\r\nConnection: close\r\nIdempotency-Key: {key}\r\n\
         Content-Type: application/json\r\nContent-Length: {length}\r\n\r\n{body}"
    )
}

/// The status and the body of a whole answer.
fn read(answer: &str) -> (&str, Value) {
    let (head, body) = answer.split_once("\r\n\r\n").unwrap_or((answer, ""));
    let status = head.split(' ').nth(1).unwrap_or("none");
    (status, serde_json::from_str(body).unwrap_or_default())
}

/// A server whose work tells when it began, and ends when the test says so. It answers with the
/// number of things that it saw before its own.
async fn slow_server(bar: &Bar, pool: DbPool) -> (SocketAddr, Arc<Notify>, Arc<Notify>) {
    let (began, may_end) = (Arc::new(Notify::new()), Arc::new(Notify::new()));
    let state = (bar.clone(), began.clone(), may_end.clone());
    let route = async move |headers: HeaderMap, JsonBody(body): JsonBody<Value>| {
        let (bar, began, may_end) = state;
        let key = idempotency_key(&headers);
        idempotent(&pool, "slow", key, &body, |tx| {
            bar.next_run();
            let (began, may_end) = (began.clone(), may_end.clone());
            Box::pin(async move {
                let seen: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM things")
                    .fetch_one(&mut **tx)
                    .await?;
                began.notify_one();
                may_end.notified().await;
                insert(tx, "slow").await?;
                Ok(answer(201, json!({ "seen": seen })))
            })
        })
        .await
    };
    let routes = Router::new().route("/things", post(route));
    let app = create_service(ServiceOptions::new(|| async { true }), routes);
    (serve(app).await, began, may_end)
}

async fn soon(wait: impl Future<Output = ()>, what: &str) {
    let in_time = timeout(Duration::from_secs(5), wait).await;
    assert!(in_time.is_ok(), "{what}");
}

/// Waits until a statement of this database waits for a lock.
async fn somebody_waits(others: &MySqlPool) {
    let query = "SELECT CAST(COUNT(*) AS CHAR) FROM performance_schema.data_locks
                 WHERE object_schema = DATABASE() AND lock_status = 'WAITING'";
    while texts(others, query).await == ["0"] {
        sleep(Duration::from_millis(10)).await;
    }
}

#[test]
fn the_second_call_of_a_real_route_waits_for_the_answer_of_the_first_one() {
    with_bar("a_real_route", async |bar, db| {
        let others = db.pool(2);
        let (address, began, may_end) = slow_server(&bar, bar.pool.clone()).await;
        let request = bytes("k1");
        let first = tokio::spawn(async move { ask(address, request.as_bytes()).await });
        soon(began.notified(), "the work of the first call begins").await;
        let request = bytes("k1");
        let second = tokio::spawn(async move { ask(address, request.as_bytes()).await });
        soon(somebody_waits(&others), "the second call waits in MySQL").await;
        assert!(!second.is_finished(), "the second call does not wait");

        // A third one, on connections that wait only 1 s for a lock, is told to come back.
        let options = others.connect_options().as_ref().clone();
        let impatient = MySqlPoolOptions::new()
            .after_connect(|connection, _| {
                Box::pin(async move {
                    sqlx::raw_sql("SET SESSION innodb_lock_wait_timeout = 1")
                        .execute(connection)
                        .await?;
                    Ok(())
                })
            })
            .connect_lazy_with(options);
        let (busy, _, _) = slow_server(&bar, impatient).await;
        let started = Instant::now();
        let third = ask(busy, bytes("k1").as_bytes()).await;
        assert!(
            started.elapsed() < Duration::from_secs(5),
            "one wait, no retry"
        );
        let text = "Too busy. Try again in a moment.";
        assert_eq!(read(&third), ("503", error("unavailable", text)));
        assert!(third.contains("retry-after: 10\r\n"), "{third}");

        may_end.notify_one();
        let first = first.await.expect("the first call ends");
        let second = second.await.expect("the second call ends");
        assert_eq!(read(&first), ("201", json!({ "seen": 0 })));
        assert_eq!(read(&second), ("201", json!({ "seen": 0 })));
        assert_eq!(bar.runs(), 1);
        assert_eq!(texts(&bar.pool, THINGS).await, ["slow"]);
    });
}

#[test]
fn twenty_pairs_of_calls_with_new_keys_all_succeed_on_an_empty_and_on_a_full_table() {
    let lines = with_bar("twenty_pairs", async |bar, _| {
        // It counts each try to write a key, also one that is rolled back: InnoDB never takes a
        // number back. A MyISAM table would keep its lock while a key waits, and hide a deadlock.
        common::run(
            &bar.pool,
            "CREATE TABLE tries (id INT AUTO_INCREMENT PRIMARY KEY);
             CREATE TRIGGER count_tries BEFORE INSERT ON idempotency_keys FOR EACH ROW
             INSERT INTO tries VALUES (NULL)",
        )
        .await;
        let app = bar.app();
        for (table, old_keys) in [("empty", 0), ("full", 1_000)] {
            common::run(&bar.pool, "DELETE FROM idempotency_keys").await;
            for number in 0..old_keys {
                sqlx::query("INSERT INTO idempotency_keys VALUES (?, 'old', 'x', '{}', ?)")
                    .bind(format!("{:03}-{number}", number * 7 % 1_000))
                    .bind("2099-01-01")
                    .execute(&bar.pool)
                    .await
                    .expect("an old key is written");
            }
            common::run(&bar.pool, "TRUNCATE tries").await;

            for pair in 0..20 {
                let barrier = Barrier::new(2);
                let call = async |name: &str| {
                    let key = format!("{:03}-{table}-{name}", pair * 37);
                    barrier.wait().await;
                    let body = json!({ "name": name });
                    send_thing(&app, &key, &body).await.status
                };
                let statuses = tokio::join!(call("a"), call("b"));
                assert_eq!(statuses, (201, 201), "{table}, pair {pair}");
            }
            let new = "SELECT `key` FROM idempotency_keys WHERE scope = 'things.create'";
            assert_eq!(texts(&bar.pool, new).await.len(), 40, "{table}: the keys");
            let next = sqlx::query("INSERT INTO tries VALUES (NULL)");
            let next = next.execute(&bar.pool).await.expect("it has a number");
            let tries = next.last_insert_id() - 1;
            assert_eq!(tries, 40, "{table}: a deadlock made a call run again");
        }
        assert_eq!(bar.runs(), 80);
    });
    assert!(
        lines.is_empty(),
        "the log has warnings or errors: {lines:#?}"
    );
}

#[test]
fn a_call_whose_caller_left_ends_and_the_repeat_gets_its_answer() {
    with_bar("the_caller_left", async |bar, _| {
        let (address, began, may_end) = slow_server(&bar, bar.pool.clone()).await;
        let mut caller = TcpStream::connect(address).await.expect("it listens");
        let sent = caller.write_all(bytes("k1").as_bytes()).await;
        sent.expect("the server reads");
        soon(began.notified(), "the work begins").await;
        drop(caller);
        // Time for the server to notice it.
        sleep(Duration::from_millis(100)).await;
        may_end.notify_one();

        let request = bytes("k1");
        let second = ask(address, request.as_bytes());
        let second = timeout(Duration::from_secs(5), second).await;
        let second = second.expect("the repeat does not run the work again");
        assert_eq!(read(&second), ("201", json!({ "seen": 0 })));
        assert_eq!(bar.runs(), 1);
        assert_eq!(texts(&bar.pool, THINGS).await, ["slow"]);
    });
}
