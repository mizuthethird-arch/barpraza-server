//! Log lines in JSON, and the layer that writes one line for each request.

use axum::extract::Request;
use axum::middleware::Next;
use axum::response::Response;
use tracing::Dispatch;
use tracing_subscriber::fmt::MakeWriter;

/// A logger that writes one JSON object per line to `output`, without secrets.
///
/// `level` is a value of LOG_LEVEL. A line has `level` (10 to 50), `time`, `msg`, the fields of the
/// event and of its spans, and `trace_id` and `span_id` while an OpenTelemetry span is active.
/// A field whose text is a JSON object or list is written as that object or list.
/// An error is written as `{ message, causes }`.
pub fn create_logger<W>(_level: &str, _output: W) -> Dispatch
where
    W: for<'a> MakeWriter<'a> + Send + Sync + 'static,
{
    Dispatch::none()
}

/// The layer around all routes, for `axum::middleware::from_fn`: the request id, the span of the
/// request, the security headers and the line `request completed` or `request errored` with
/// `req` { id, method, url, query, headers }, `res` { statusCode, headers } and `responseTime` in ms.
pub async fn request_log(request: Request, next: Next) -> Response {
    next.run(request).await
}
