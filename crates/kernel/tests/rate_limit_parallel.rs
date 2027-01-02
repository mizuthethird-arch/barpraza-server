//! Tries at the same moment: nobody gets past the limit, and right ones leave nothing behind.

#[allow(dead_code)] // Each test program uses only a part of these.
mod common;
#[allow(dead_code)]
mod http_tools;
#[allow(dead_code)]
mod limit_tools;

use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

use axum::Router;
use axum::http::StatusCode;
use axum::routing::post as on_post;
use common::{TestDb, database};
use http_tools::send;
use kernel::Clock;
use kernel::clock::FixedClock;
use kernel::http::limits::{LimitStore, MemoryStore, MySqlStore, by_body_field, limit_key};
use kernel::http::rate_limit_failures;
use limit_tools::{bus_pool, migrate_bus, request, service};
use serde_json::json;
use time::macros::datetime;
use tokio::task::JoinSet;

const MINUTE: Duration = Duration::from_secs(60);

async fn mysql_store(db: &TestDb) -> Arc<dyn LimitStore> {
    migrate_bus(db).await;
    let clock = FixedClock::new(datetime!(2030-02-28 23:59:30 UTC));
    Arc::new(MySqlStore::new(bus_pool(db), Clock::Fixed(clock)))
}

/// Sends 20 tries at the same time to a slow route that answers with this status. Gives how many
/// reached the route, and how many were answered with this status and with 429.
async fn twenty_tries(store: Arc<dyn LimitStore>, limit: u32, answer: StatusCode) -> [usize; 3] {
    let reached = Arc::new(AtomicU32::new(0));
    let counter = reached.clone();
    let slow = async move || {
        counter.fetch_add(1, Ordering::SeqCst);
        tokio::time::sleep(Duration::from_millis(500)).await;
        answer
    };
    let limit = rate_limit_failures(store, by_body_field("code", "code"), limit, MINUTE);
    let app = service(Router::new().route("/code", on_post(slow).layer(limit)));

    let mut tries = JoinSet::new();
    for _ in 0..20 {
        let app = app.clone();
        let body = json!({ "code": "1234" });
        let request = request("/code", Some("10.0.0.1"), &body);
        tries.spawn(async move { send(&app, request).await.status });
    }
    let statuses = tries.join_all().await;
    let count = |wanted: u16| statuses.iter().filter(|status| **status == wanted).count();
    let reached = reached.load(Ordering::SeqCst) as usize;
    [reached, count(answer.as_u16()), count(429)]
}

/// The count of the next hit on the key of the tries.
async fn next_count(store: &Arc<dyn LimitStore>) -> u32 {
    let hit = store.hit(&limit_key("code", "1234"), MINUTE).await;
    hit.expect("the hit counts").count
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn twenty_wrong_tries_at_once_reach_the_route_5_times_with_the_store_in_memory() {
    let store: Arc<dyn LimitStore> = Arc::new(MemoryStore::new());
    let found = twenty_tries(store.clone(), 5, StatusCode::UNAUTHORIZED).await;
    assert_eq!(found, [5, 5, 15], "reached, 401, 429");
    assert_eq!(next_count(&store).await, 21, "each try counts");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn twenty_wrong_tries_at_once_reach_the_route_5_times_with_the_store_in_mysql() {
    let db = database(file!(), "twenty_wrong_tries").await;
    let store = mysql_store(&db).await;
    let found = twenty_tries(store.clone(), 5, StatusCode::UNAUTHORIZED).await;
    assert_eq!(found, [5, 5, 15], "reached, 401, 429");
    assert_eq!(next_count(&store).await, 21, "each try counts");

    // Each hit reads its own number.
    let mut hits = JoinSet::new();
    for _ in 0..20 {
        let store = store.clone();
        hits.spawn(async move { store.hit("one key", MINUTE).await.map(|hit| hit.count) });
    }
    let counts = hits.join_all().await.into_iter();
    let mut counts: Vec<u32> = counts.map(|count| count.expect("it counts")).collect();
    counts.sort_unstable();
    assert_eq!(counts, Vec::from_iter(1..=20));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn twenty_right_tries_at_once_all_pass_and_leave_a_count_of_0() {
    let db = database(file!(), "twenty_right_tries").await;
    let memory: Arc<dyn LimitStore> = Arc::new(MemoryStore::new());
    for (name, store) in [("memory", memory), ("MySQL", mysql_store(&db).await)] {
        let found = twenty_tries(store.clone(), 20, StatusCode::ACCEPTED).await;
        assert_eq!(found, [20, 20, 0], "{name}: reached, 202, 429");
        assert_eq!(next_count(&store).await, 1, "{name}: the first one again");
    }
}
