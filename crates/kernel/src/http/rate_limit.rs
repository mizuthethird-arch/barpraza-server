//! Limits on how often one address, one e-mail or one of anything else may try, in fixed windows.

mod keys;
mod stores;

use std::mem;
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll};
use std::time::Duration;

use axum::extract::Request;
use axum::response::{IntoResponse, Response};
use tower::{Layer, Service};

pub use keys::{LimitKey, by_address, by_body_field, by_header, limit_key};
pub use stores::{Hit, LimitStore, MemoryStore, MySqlStore};

use crate::error::{AppError, ErrorCode};

/// The layer of a route with one rule or several. It stands inside of `create_service`, which reads
/// the address and the JSON body before.
#[derive(Clone)]
pub struct RateLimit {
    store: Arc<dyn LimitStore>,
    rules: Vec<Rule>,
}

#[derive(Clone)]
struct Rule {
    key: LimitKey,
    limit: u32,
    window: Duration,
    /// Takes the try back when the answer is under 400.
    only_failures: bool,
}

/// At most `limit` requests in each window.
pub fn rate_limit(
    store: Arc<dyn LimitStore>,
    key: LimitKey,
    limit: u32,
    window: Duration,
) -> RateLimit {
    without_rules(store).and(key, limit, window)
}

/// At most `limit` requests in each window that are answered with 400 or above.
///
/// A try counts before its route runs, so that wrong tries at the same moment cannot pass the
/// limit. So right ones at the same moment can be refused too.
///
/// A GET whose caller leaves before the answer stays counted, because nobody takes its try back. A
/// request that changes something runs to its end.
pub fn rate_limit_failures(
    store: Arc<dyn LimitStore>,
    key: LimitKey,
    limit: u32,
    window: Duration,
) -> RateLimit {
    without_rules(store).and_failures(key, limit, window)
}

fn without_rules(store: Arc<dyn LimitStore>) -> RateLimit {
    let rules = Vec::new();
    RateLimit { store, rules }
}

impl RateLimit {
    /// One more rule, as `rate_limit`, with the same store.
    pub fn and(self, key: LimitKey, limit: u32, window: Duration) -> Self {
        self.with_rule(key, limit, window, false)
    }

    /// One more rule, as `rate_limit_failures`, with the same store.
    pub fn and_failures(self, key: LimitKey, limit: u32, window: Duration) -> Self {
        self.with_rule(key, limit, window, true)
    }

    fn with_rule(
        mut self,
        key: LimitKey,
        limit: u32,
        window: Duration,
        only_failures: bool,
    ) -> Self {
        self.rules.push(Rule {
            key,
            limit,
            window,
            only_failures,
        });
        self
    }

    /// The rules that count this request, each with its key in the store.
    fn rules_for(&self, request: &Request) -> Vec<(String, Rule)> {
        self.rules
            .iter()
            .filter_map(|rule| Some((rule.key.of(request)?, rule.clone())))
            .collect()
    }

    /// Counts the request under all rules, also when the first one refuses it. The error is 429
    /// with the longest wait, or the error of the store, which ends the count.
    async fn count(&self, rules: &[(String, Rule)]) -> Result<(), AppError> {
        let mut longest_wait = None;
        for (key, rule) in rules {
            let hit = self.store.hit(key, rule.window).await?;
            if hit.count > rule.limit {
                longest_wait = longest_wait.max(Some(hit.resets_in));
            }
        }
        longest_wait.map_or(Ok(()), |wait| Err(too_many_requests(wait)))
    }

    async fn take_back(&self, rules: &[(String, Rule)]) {
        for (key, rule) in rules {
            if rule.only_failures {
                // The route has done its work, so its answer goes out. The try stays counted.
                let _ = self.store.undo(key).await;
            }
        }
    }
}

fn too_many_requests(wait: Duration) -> AppError {
    // Rounded up: after that time the window has ended.
    let seconds = wait.as_nanos().div_ceil(1_000_000_000);
    let seconds = u32::try_from(seconds).unwrap_or(u32::MAX);
    let text = "Too many requests. Try again later.";
    AppError::new(ErrorCode::RateLimited, text).retry_after(seconds)
}

impl<S> Layer<S> for RateLimit {
    type Service = LimitedRoute<S>;

    fn layer(&self, route: S) -> LimitedRoute<S> {
        let limit = self.clone();
        LimitedRoute { limit, route }
    }
}

/// A route behind its limits.
#[derive(Clone)]
pub struct LimitedRoute<S> {
    limit: RateLimit,
    route: S,
}

impl<S> Service<Request> for LimitedRoute<S>
where
    S: Service<Request, Response = Response> + Clone + Send + 'static,
    S::Future: Send,
{
    type Response = Response;
    type Error = S::Error;
    type Future = Pin<Box<dyn Future<Output = Result<Response, S::Error>> + Send>>;

    fn poll_ready(&mut self, context: &mut Context<'_>) -> Poll<Result<(), S::Error>> {
        self.route.poll_ready(context)
    }

    fn call(&mut self, request: Request) -> Self::Future {
        // `poll_ready` has asked this route and not its copy, so the copy stays here.
        let copy = self.route.clone();
        let mut route = mem::replace(&mut self.route, copy);
        let limit = self.limit.clone();
        // Before the future: a reference to a request cannot go to another thread.
        let rules = limit.rules_for(&request);

        Box::pin(async move {
            if let Err(error) = limit.count(&rules).await {
                return Ok(error.into_response());
            }
            let response = route.call(request).await?;
            if response.status().as_u16() < 400 {
                limit.take_back(&rules).await;
            }
            Ok(response)
        })
    }
}
