//! Limits on how often one address, one e-mail or one of anything else may try, in fixed windows.

use std::sync::Arc;
use std::time::Duration;

use axum::extract::Request;
use tower::Layer;

use crate::clock::Clock;
use crate::db::{DbFuture, DbPool};
use crate::error::AppError;

/// A counted try.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Hit {
    /// The tries in this window, with this one.
    pub count: u32,
    /// The time until the window ends.
    pub resets_in: Duration,
}

/// Counts the tries of each key in a fixed window, which starts with the first try.
pub trait LimitStore: Send + Sync {
    fn hit<'a>(&'a self, key: &'a str, window: Duration) -> DbFuture<'a, Hit>;
    /// Takes one try back.
    fn undo<'a>(&'a self, key: &'a str) -> DbFuture<'a, ()>;
}

/// Counts in this process. A restart forgets everything.
#[derive(Default)]
pub struct MemoryStore;

impl MemoryStore {
    pub fn new() -> Self {
        Self
    }

    /// The keys that it holds.
    pub fn keys(&self) -> Vec<String> {
        Vec::new()
    }
}

impl LimitStore for MemoryStore {
    fn hit<'a>(&'a self, _key: &'a str, _window: Duration) -> DbFuture<'a, Hit> {
        Box::pin(async { Err(not_built()) })
    }

    fn undo<'a>(&'a self, _key: &'a str) -> DbFuture<'a, ()> {
        Box::pin(async { Err(not_built()) })
    }
}

/// Counts in `rate_limits` of the schema `bus`. A restart forgets nothing.
pub struct MySqlStore;

impl MySqlStore {
    pub fn new(bus_pool: DbPool, clock: Clock) -> Self {
        let _ = (bus_pool, clock);
        Self
    }
}

impl LimitStore for MySqlStore {
    fn hit<'a>(&'a self, _key: &'a str, _window: Duration) -> DbFuture<'a, Hit> {
        Box::pin(async { Err(not_built()) })
    }

    fn undo<'a>(&'a self, _key: &'a str) -> DbFuture<'a, ()> {
        Box::pin(async { Err(not_built()) })
    }
}

fn not_built() -> AppError {
    AppError::internal("not built".into())
}

/// What a rule counts by.
pub struct LimitKey;

impl LimitKey {
    /// `value` gives None when the rule does not count this request.
    pub fn new(
        name: impl Into<String>,
        value: impl Fn(&Request) -> Option<String> + Send + Sync + 'static,
    ) -> Self {
        let _ = (name.into(), value);
        Self
    }
}

pub fn by_address(name: impl Into<String>) -> LimitKey {
    LimitKey::new(name, |_| None)
}

pub fn by_body_field(name: impl Into<String>, field: impl Into<String>) -> LimitKey {
    let _ = field.into();
    LimitKey::new(name, |_| None)
}

pub fn by_header(name: impl Into<String>, header: impl Into<String>) -> LimitKey {
    let _ = header.into();
    LimitKey::new(name, |_| None)
}

/// The key in the store: 64 hex characters.
pub fn limit_key(name: &str, value: &str) -> String {
    let _ = (name, value);
    String::new()
}

/// The layer of a route with one rule or several.
#[derive(Clone)]
pub struct RateLimit;

/// At most `limit` requests in each window.
pub fn rate_limit(
    store: Arc<dyn LimitStore>,
    key: LimitKey,
    limit: u32,
    window: Duration,
) -> RateLimit {
    let _ = store;
    RateLimit.and(key, limit, window)
}

/// At most `limit` requests in each window that are answered with 400 or above.
pub fn rate_limit_failures(
    store: Arc<dyn LimitStore>,
    key: LimitKey,
    limit: u32,
    window: Duration,
) -> RateLimit {
    let _ = store;
    RateLimit.and_failures(key, limit, window)
}

impl RateLimit {
    pub fn and(self, key: LimitKey, limit: u32, window: Duration) -> Self {
        let _ = (key, limit, window);
        self
    }

    pub fn and_failures(self, key: LimitKey, limit: u32, window: Duration) -> Self {
        let _ = (key, limit, window);
        self
    }
}

impl<S> Layer<S> for RateLimit {
    type Service = S;

    fn layer(&self, route: S) -> S {
        route
    }
}
