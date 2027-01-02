//! A request that changes something runs to its end, also when its caller has left.

use axum::extract::{Request, State};
use axum::http::Method;
use axum::middleware::Next;
use axum::response::Response;
use opentelemetry::Context as TraceContext;
use opentelemetry::context::FutureExt;
use tokio::sync::watch;
use tracing::{Instrument, Span};

use crate::error::AppError;
use crate::workers::guarded;

/// Counts the requests that run in a task of their own, for the shutdown. All copies count together.
/// The server makes one and gives a copy to every router; no static, so that two servers in one
/// process do not wait for each other.
///
/// A request counts before its task is spawned, so that a caller that leaves at once leaves no gap.
#[derive(Clone, Default)]
pub struct RunningRequests {
    number: watch::Sender<usize>,
}

impl RunningRequests {
    pub fn new() -> Self {
        Self::default()
    }

    /// Returns when no request runs in a task of its own, at once when there is none. Requests can
    /// still come in afterwards, so the server must have stopped before.
    pub async fn wait_until_idle(&self) {
        let mut number = self.number.subscribe();
        // An error would say that no sender is left, but `self` holds one.
        let _ = number.wait_for(|number| *number == 0).await;
    }

    fn count(&self) -> CountedRequest {
        self.number.send_modify(|number| *number += 1);
        CountedRequest {
            running: self.clone(),
        }
    }
}

/// One request in the counter. It is taken away on drop, so a panic does not leave it there.
struct CountedRequest {
    running: RunningRequests,
}

impl Drop for CountedRequest {
    fn drop(&mut self) {
        self.running.number.send_modify(|number| *number -= 1);
    }
}

/// The layer that runs every request but GET and HEAD in a task of its own and waits for its answer.
/// When the caller leaves, only the waiting ends. A panic of the route is 500 `internal`.
pub(super) async fn run_to_end(
    State(running): State<RunningRequests>,
    request: Request,
    next: Next,
) -> Result<Response, AppError> {
    if matches!(*request.method(), Method::GET | Method::HEAD) {
        return Ok(next.run(request).await);
    }

    let counted = running.count();
    // `guarded` passes on only the tracing span, and an event of the route needs the trace too.
    let route = next.run(request).with_context(TraceContext::current());
    // `guarded` ends its work when it is dropped, so it stands inside of the task.
    let work = async move {
        let _counted = counted;
        guarded(async { Ok(route.await) }).await
    };
    let task = tokio::spawn(work.instrument(Span::current()));
    // Only the end of the runtime ends the task before its work.
    task.await
        .unwrap_or_else(|_| Err(AppError::internal("cancelled".into())))
}
