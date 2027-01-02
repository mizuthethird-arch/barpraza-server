//! What the tests of the rate limits share: a service with limited routes, and its callers.

use std::net::SocketAddr;
use std::path::Path;

use axum::Router;
use axum::body::Body;
use axum::extract::{ConnectInfo, Request};
use kernel::db::{DbPool, create_bus_pool};
use kernel::http::{ServiceOptions, create_service};
use kernel::migrate::run_migrations;
use serde_json::Value;

use crate::common::TestDb;
use crate::http_tools::{Answer, send};

const BUS_MIGRATIONS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/migrations_bus");

/// The routes behind the layers of every module, with one trusted proxy.
pub fn service(routes: Router) -> Router {
    create_service(ServiceOptions::new(|| async { true }), routes)
}

/// A JSON request that the proxy sends for this address. None: nobody knows the address.
pub fn request(path: &str, address: Option<&str>, body: &Value) -> Request {
    let mut request = Request::post(path).header("Content-Type", "application/json");
    if let Some(address) = address {
        let proxy = SocketAddr::from(([127, 0, 0, 1], 9_000));
        request = request.header("X-Forwarded-For", address);
        request = request.extension(ConnectInfo(proxy));
    }
    let body = Body::from(body.to_string());
    request.body(body).expect("the request is valid")
}

pub async fn post(app: &Router, path: &str, address: &str, body: &Value) -> Answer {
    send(app, request(path, Some(address), body)).await
}

/// A pool of the bus, as each instance of the server has one.
pub fn bus_pool(db: &TestDb) -> DbPool {
    create_bus_pool(&db.config(8))
}

/// An empty bus.
pub async fn migrate_bus(db: &TestDb) {
    run_migrations(&bus_pool(db), Path::new(BUS_MIGRATIONS))
        .await
        .expect("migrations_bus makes the tables of the bus");
}
