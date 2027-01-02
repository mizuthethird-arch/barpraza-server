//! The store in MySQL, shared by two instances of the server. The time comes from a clock that the
//! tests set, and not from MySQL.

use std::sync::Arc;
use std::time::Duration;

use axum::Router;
use axum::routing::post as on_post;
use kernel::clock::FixedClock;
use kernel::error::ErrorCode;
use kernel::http::limits::{LimitStore, MySqlStore, by_address, by_body_field};
use kernel::http::rate_limit;
use kernel::{AppError, Clock};
use serde_json::json;
use sqlx::MySqlPool;
use time::macros::datetime;

use crate::common::{TestDb, database, run, texts};
use crate::limit_tools::{bus_pool, migrate_bus, post, service};

const MINUTE: Duration = Duration::from_secs(60);
const WINDOW: Duration = Duration::from_millis(300);

/// Far from the real time: a store that asks MySQL for the time is red.
fn clock() -> FixedClock {
    FixedClock::new(datetime!(2030-02-28 23:59:30 UTC))
}

fn store(db: &TestDb, clock: &FixedClock) -> MySqlStore {
    MySqlStore::new(bus_pool(db), Clock::Fixed(clock.clone()))
}

/// An instance with a pool and a store of its own. Every sign-in is wrong.
fn instance(db: &TestDb, clock: &FixedClock) -> Router {
    let store = Arc::new(store(db, clock));
    let limit = rate_limit(store, by_address("login-ip"), 10, MINUTE);
    let limit = limit.and(by_body_field("login-email", "email"), 3, MINUTE * 15);
    let wrong =
        || async { AppError::new(ErrorCode::InvalidCredentials, "Wrong email or password") };
    service(Router::new().route("/login", on_post(wrong).layer(limit)))
}

async fn bus(test: &str) -> TestDb {
    let db = database(file!(), test).await;
    migrate_bus(&db).await;
    db
}

async fn hit(store: &MySqlStore, key: &str) -> (u32, Duration) {
    let hit = store.hit(key, WINDOW).await.expect("the hit counts");
    (hit.count, hit.resets_in)
}

#[tokio::test]
async fn t037_rate_limits_shared_by_two_instances_on_a_real_valkey_rejects_the_11th_attempt_from_one_ip_on_either()
 {
    let (db, clock) = (bus("the_11th_attempt").await, clock());
    let (a, b) = (instance(&db, &clock), instance(&db, &clock));
    for number in 0..10 {
        let app = if number % 2 == 0 { &a } else { &b };
        let body = json!({ "email": format!("u{number}@example.com") });
        let answer = post(app, "/login", "10.1.1.1", &body).await;
        assert_eq!(answer.status, 401, "attempt {}", number + 1);
    }

    clock.advance(Duration::from_millis(20_500));
    let body = json!({ "email": "z@example.com" });
    let refused = post(&b, "/login", "10.1.1.1", &body).await;
    assert_eq!(refused.status, 429);
    assert_eq!(refused.headers["retry-after"], "40", "39.5 s are left");
    let other = post(&a, "/login", "10.1.1.2", &json!({})).await;
    assert_eq!(other.status, 401, "another address");

    let keys = texts(&db.pool(1), "SELECT limit_key FROM rate_limits").await;
    assert_eq!(keys.len(), 2 + 11, "two addresses and 11 e-mails");
    assert!(keys.iter().all(|key| key.len() == 64), "{keys:?}");
}

#[tokio::test]
async fn t037_rate_limits_shared_by_two_instances_on_a_real_valkey_counts_an_email_across_instances_and_ips()
 {
    let (db, clock) = (bus("an_email").await, clock());
    let (a, b) = (instance(&db, &clock), instance(&db, &clock));
    let body = json!({ "email": "ana@example.com" });
    let mut statuses = Vec::new();
    for (app, address) in [
        (&a, "10.2.0.1"),
        (&b, "10.2.0.2"),
        (&a, "10.2.0.3"),
        (&b, "10.2.0.4"),
    ] {
        statuses.push(post(app, "/login", address, &body).await.status);
    }
    assert_eq!(statuses, [401, 401, 401, 429]);
}

#[tokio::test]
async fn t037_rate_limits_shared_by_two_instances_on_a_real_valkey_expires_the_window_in_valkey() {
    let (db, clock) = (bus("the_window").await, clock());
    let (store, pool) = (store(&db, &clock), db.pool(1));
    let ms = Duration::from_millis;
    assert_eq!(hit(&store, "k").await, (1, WINDOW));
    clock.advance(ms(299));
    assert_eq!(hit(&store, "k").await, (2, ms(1)), "the last ms");
    clock.advance(ms(1));
    assert_eq!(hit(&store, "k").await, (1, WINDOW), "a new window");

    // Once in 100 hits the store deletes up to 1,000 windows that have ended.
    add_old_windows(&pool).await;
    for _ in 0..97 {
        hit(&store, "k").await;
    }
    let after = count_old_and_all(&pool).await;
    assert_eq!(after, ["200 202"], "old ones and all, after 100 hits");
    for _ in 0..100 {
        hit(&store, "k").await;
    }
    let after = count_old_and_all(&pool).await;
    assert_eq!(after, ["0 2"], "old ones and all, after 200 hits");

    // A clean-up that fails is no error of the hit, and the hit is saved.
    add_old_windows(&pool).await;
    run(
        &pool,
        "CREATE TRIGGER no_delete BEFORE DELETE ON rate_limits FOR EACH ROW
         SIGNAL SQLSTATE '45000' SET MESSAGE_TEXT = 'no'",
    )
    .await;
    for number in 1..=100 {
        assert_eq!(hit(&store, "without clean-up").await.0, number);
    }
    assert_eq!(count_old_and_all(&pool).await, ["1200 1203"]);

    // DATETIME(3) rounds up, and a window must not become longer by that.
    clock.advance(Duration::from_micros(600));
    let resets_in = hit(&store, "between two ms").await.1;
    assert!(resets_in <= WINDOW, "{resets_in:?} is over the window");
}

/// 1,200 windows that have ended, and one that runs.
async fn add_old_windows(pool: &MySqlPool) {
    run(
        pool,
        "SET cte_max_recursion_depth = 2000;
         INSERT INTO rate_limits (limit_key, hits, window_ends_at)
         WITH RECURSIVE n (i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 1200)
         SELECT CONCAT('old ', i), 1, '2030-02-28 23:00:00' FROM n;
         INSERT IGNORE INTO rate_limits (limit_key, hits, window_ends_at)
         VALUES ('runs', 1, '2030-03-01 00:10:00')",
    )
    .await;
}

async fn count_old_and_all(pool: &MySqlPool) -> Vec<String> {
    let query = "SELECT CONCAT(SUM(limit_key LIKE 'old %'), ' ', COUNT(*)) FROM rate_limits";
    texts(pool, query).await
}

#[tokio::test]
async fn t037_rate_limits_shared_by_two_instances_on_a_real_valkey_undoes_a_hit_in_valkey() {
    let (db, clock) = (bus("an_undo").await, clock());
    let store = store(&db, &clock);
    hit(&store, "other").await;
    hit(&store, "u").await;
    hit(&store, "u").await;
    clock.advance(Duration::from_millis(100));
    let left = Duration::from_millis(200);
    store.undo("u").await.expect("the undo works");
    assert_eq!(
        hit(&store, "u").await,
        (2, left),
        "an undo keeps the window"
    );

    for _ in 0..4 {
        store.undo("u").await.expect("an undo at 0 is no error");
        store.undo("missing").await.expect("nor one without a row");
    }
    assert_eq!(hit(&store, "u").await, (1, left), "never under 0");
    assert_eq!(hit(&store, "missing").await.0, 1);
    assert_eq!(hit(&store, "other").await.0, 2, "another key");
}

#[tokio::test]
async fn a_used_up_limit_is_still_refused_by_a_new_store_and_a_new_pool() {
    let (db, clock) = (bus("a_restart").await, clock());
    let body = json!({ "email": "ana@example.com" });
    for expected in [401, 401, 401, 429] {
        // Each try has an instance of its own, which ends with it.
        let app = instance(&db, &clock);
        let status = post(&app, "/login", "10.3.0.1", &body).await.status;
        assert_eq!(status, expected);
    }
}
