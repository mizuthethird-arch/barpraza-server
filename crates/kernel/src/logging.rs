//! Log lines in JSON, and the layer that writes one line for each request.

use std::error::Error;
use std::fmt;
use std::io::Write;
use std::iter;
use std::thread;
use std::time::Instant;

use axum::extract::Request;
use axum::http::{HeaderMap, HeaderName, HeaderValue};
use axum::middleware::Next;
use axum::response::Response;
use opentelemetry::Context as TraceContext;
use opentelemetry::context::FutureExt;
use opentelemetry::trace::TraceContextExt;
use serde_json::{Map, Value, json};
use time::OffsetDateTime;
use time::macros::format_description;
use tracing::field::{Field, Visit};
use tracing::span::{Attributes, Id, Record};
use tracing::{Dispatch, Event, Instrument, Level, Span, Subscriber};
use tracing_subscriber::Registry;
use tracing_subscriber::filter::{LevelFilter, filter_fn};
use tracing_subscriber::fmt::MakeWriter;
use tracing_subscriber::layer::{Context, Layer, SubscriberExt};
use tracing_subscriber::registry::LookupSpan;
use uuid::Uuid;

use crate::scrub::{percent_decoded, read_json, scrub, scrub_query_value, scrub_value};
use crate::telemetry::{RequestTrace, send_line};

/// The headers that helmet 8.3.0 sets without options.
const SECURITY_HEADERS: [(&str, &str); 12] = [
    (
        "content-security-policy",
        "default-src 'self';base-uri 'self';font-src 'self' https: data:;\
         form-action 'self';frame-ancestors 'self';img-src 'self' data:;object-src 'none';\
         script-src 'self';script-src-attr 'none';style-src 'self' https: 'unsafe-inline';\
         upgrade-insecure-requests",
    ),
    ("cross-origin-opener-policy", "same-origin"),
    ("cross-origin-resource-policy", "same-origin"),
    ("origin-agent-cluster", "?1"),
    ("referrer-policy", "no-referrer"),
    (
        "strict-transport-security",
        "max-age=31536000; includeSubDomains",
    ),
    ("x-content-type-options", "nosniff"),
    ("x-dns-prefetch-control", "off"),
    ("x-download-options", "noopen"),
    ("x-frame-options", "SAMEORIGIN"),
    ("x-permitted-cross-domain-policies", "none"),
    ("x-xss-protection", "0"),
];

/// The id of a request, for its handler: it lies in the extensions of the request.
#[derive(Clone)]
pub struct RequestId(pub String);

/// The crates that carry the export. Each export would write lines that need an export again.
const EXPORT_CRATES: [&str; 3] = ["hyper", "opentelemetry", "reqwest"];

const REQUEST_ID: HeaderName = HeaderName::from_static("x-request-id");

/// A logger that writes one JSON object per line to `output`, without secrets.
///
/// `level` is a value of LOG_LEVEL. A line has `level` (10 to 50), `time`, `msg`, the fields of the
/// event and of its spans, and `trace_id` and `span_id` while an OpenTelemetry span is active.
/// A field whose text is a JSON object or list is written as that object or list.
/// An error is written as `{ message, causes }`. The lines of `EXPORT_CRATES` are left out.
/// While an export runs, it is given each line too, a long one without its fields.
pub fn create_logger<W>(level: &str, output: W) -> Dispatch
where
    W: for<'a> MakeWriter<'a> + Send + Sync + 'static,
{
    let level = level_filter(level);
    let filter = filter_fn(move |line| *line.level() <= level && !is_of_the_export(line.target()));
    let lines = JsonLines { output }.with_filter(filter.with_max_level_hint(level));
    Dispatch::new(Registry::default().with(lines))
}

fn is_of_the_export(target: &str) -> bool {
    EXPORT_CRATES.iter().any(|name| target.starts_with(name))
}

/// The layer around all routes, for `axum::middleware::from_fn`: the request id, the span of the
/// request, the security headers and the line `request completed` or `request errored` with
/// `req` { id, method, url, query, headers }, `res` { statusCode, headers } and `responseTime` in ms.
/// A request without an answer writes `request aborted`, or `request errored` after a panic.
/// While an export runs, the request has an OpenTelemetry span too and its duration is counted.
pub async fn request_log(mut request: Request, next: Next) -> Response {
    let started = Instant::now();
    let id = request_id(request.headers());
    // Replaced, so that nobody behind this layer reads or logs an id that was refused.
    set_id_header(request.headers_mut(), &id);
    request.extensions_mut().insert(RequestId(id.clone()));
    // The level `error` keeps the span, and so `req`, on every line that is written.
    let span = tracing::error_span!("request", req = %request_facts(&id, &request));

    let trace = RequestTrace::start(&request);
    let context = trace
        .as_ref()
        .map_or_else(TraceContext::current, RequestTrace::context);

    let mut unanswered = Unanswered {
        span: span.clone(),
        trace,
        context: context.clone(),
        started,
        answered: false,
    };

    let work = next.run(request).instrument(span.clone());
    let mut response = work.with_context(context.clone()).await;

    unanswered.answered = true;
    set_answer_headers(response.headers_mut(), &id);
    let _active = context.attach();
    span.in_scope(|| log_answer(&response, milliseconds_since(started)));
    if let Some(trace) = &unanswered.trace {
        trace.end(response.status(), started.elapsed());
    }
    response
}

/// Writes the line of a request that never got its answer: it is dropped when the caller hangs
/// up, or when the handler panics. Ends its OpenTelemetry span too.
struct Unanswered {
    span: Span,
    trace: Option<RequestTrace>,
    context: TraceContext,
    started: Instant,
    answered: bool,
}

impl Drop for Unanswered {
    fn drop(&mut self) {
        if self.answered {
            return;
        }
        let milliseconds = milliseconds_since(self.started);
        let _active = self.context.clone().attach();
        self.span.in_scope(|| {
            if thread::panicking() {
                // The text of the panic can hold anything, so the line never has it.
                let err = json!({ "message": "panic" });
                tracing::info!(%err, responseTime = milliseconds, "request errored");
            } else {
                tracing::info!(responseTime = milliseconds, "request aborted");
            }
        });
        if let Some(trace) = &self.trace {
            trace.end_without_answer();
        }
    }
}

fn milliseconds_since(started: Instant) -> f64 {
    started.elapsed().as_secs_f64() * 1000.0
}

/// `fatal` and `silent` write nothing: tracing has no level above `error`.
fn level_filter(level: &str) -> LevelFilter {
    match level {
        "fatal" | "silent" => LevelFilter::OFF,
        other => other.parse().unwrap_or(LevelFilter::INFO),
    }
}

/// The incoming id if it is a UUID, else a new one.
fn request_id(headers: &HeaderMap) -> String {
    let incoming = headers.get(REQUEST_ID).and_then(|id| id.to_str().ok());
    match incoming.filter(|id| is_uuid(id)) {
        Some(id) => id.to_string(),
        None => Uuid::new_v4().to_string(),
    }
}

/// Hexadecimal digits in the form 8-4-4-4-12.
fn is_uuid(text: &str) -> bool {
    text.len() == 36
        && text.bytes().enumerate().all(|(at, byte)| match at {
            8 | 13 | 18 | 23 => byte == b'-',
            _ => byte.is_ascii_hexdigit(),
        })
}

fn request_facts(id: &str, request: &Request) -> Value {
    let uri = request.uri();
    json!({
        "id": id,
        "method": request.method().as_str(),
        "url": uri.path_and_query().map_or("/", |url| url.as_str()),
        "query": query_facts(uri.query().unwrap_or_default()),
        "headers": header_facts(request.headers()),
    })
}

/// The query as an object. The values of a name that comes twice are joined.
fn query_facts(query: &str) -> Value {
    let mut facts = Map::new();
    for pair in query.split('&').filter(|pair| !pair.is_empty()) {
        let (name, value) = pair.split_once('=').unwrap_or((pair, ""));
        let name = percent_decoded(name);
        let value = scrub_query_value(&name, value);
        add_fact(&mut facts, name, value);
    }
    Value::Object(facts)
}

fn header_facts(headers: &HeaderMap) -> Value {
    let mut facts = Map::new();
    for (name, value) in headers {
        let value = String::from_utf8_lossy(value.as_bytes()).into_owned();
        add_fact(&mut facts, name.to_string(), value);
    }
    Value::Object(facts)
}

fn add_fact(facts: &mut Map<String, Value>, name: String, value: String) {
    // Appended in place: a copy for each repeated name would be slow on a long query.
    if let Some(Value::String(earlier)) = facts.get_mut(&name) {
        earlier.push_str(", ");
        earlier.push_str(&value);
    } else {
        facts.insert(name, Value::from(value));
    }
}

fn set_id_header(headers: &mut HeaderMap, id: &str) {
    if let Ok(id) = HeaderValue::from_str(id) {
        headers.insert(REQUEST_ID, id);
    }
}

/// The id, and the security headers that the route did not set itself.
fn set_answer_headers(headers: &mut HeaderMap, id: &str) {
    set_id_header(headers, id);
    for (name, value) in SECURITY_HEADERS {
        headers
            .entry(HeaderName::from_static(name))
            .or_insert(HeaderValue::from_static(value));
    }
}

fn log_answer(response: &Response, milliseconds: f64) {
    let status = response.status();
    let res = json!({
        "statusCode": status.as_u16(),
        "headers": header_facts(response.headers()),
    });
    // Both at the level info, as in the Node services. The error itself has its own line.
    if status.is_server_error() {
        tracing::info!(%res, responseTime = milliseconds, "request errored");
    } else {
        tracing::info!(%res, responseTime = milliseconds, "request completed");
    }
}

/// The part of the logger that writes each event as one line.
struct JsonLines<W> {
    output: W,
}

/// The fields of a span, kept with it for the lines that are written inside it.
struct SpanFields(Map<String, Value>);

impl<S, W> Layer<S> for JsonLines<W>
where
    S: Subscriber + for<'a> LookupSpan<'a>,
    W: for<'a> MakeWriter<'a> + 'static,
{
    fn on_new_span(&self, attributes: &Attributes<'_>, id: &Id, context: Context<'_, S>) {
        let mut fields = Map::new();
        attributes.record(&mut Fields(&mut fields));
        if let Some(span) = context.span(id) {
            span.extensions_mut().insert(SpanFields(fields));
        }
    }

    fn on_record(&self, id: &Id, values: &Record<'_>, context: Context<'_, S>) {
        let Some(span) = context.span(id) else {
            return;
        };
        if let Some(SpanFields(fields)) = span.extensions_mut().get_mut() {
            values.record(&mut Fields(fields));
        }
    }

    fn on_event(&self, event: &Event<'_>, context: Context<'_, S>) {
        let mut line = Map::new();
        // The outer span first, so the nearest value of a name wins.
        for span in context
            .event_scope(event)
            .into_iter()
            .flat_map(|s| s.from_root())
        {
            if let Some(SpanFields(fields)) = span.extensions().get() {
                line.extend(fields.clone());
            }
        }
        event.record(&mut Fields(&mut line));
        add_line_facts(&mut line, *event.metadata().level());

        // The message stays a text, also when it is JSON, so it is scrubbed as one.
        let msg = scrub(line.get("msg").and_then(Value::as_str).unwrap_or_default());
        line.remove("msg");
        let mut line = scrub_value(Value::Object(line));
        line["msg"] = Value::from(msg);
        let text = format!("{line}\n");
        // A logger has nowhere to report that it cannot write.
        let _ = self.output.make_writer().write_all(text.as_bytes());
        send_line(&line, text.trim_end().len());
    }
}

/// What every line has: its level, its time, a message and the ids of the active trace.
fn add_line_facts(line: &mut Map<String, Value>, level: Level) {
    line.insert("level".to_string(), Value::from(level_number(level)));
    line.insert("time".to_string(), Value::from(now()));

    let context = TraceContext::current();
    let span = context.span();
    let ids = span.span_context();
    if ids.is_valid() {
        line.insert(
            "trace_id".to_string(),
            Value::from(ids.trace_id().to_string()),
        );
        line.insert(
            "span_id".to_string(),
            Value::from(ids.span_id().to_string()),
        );
    }
}

/// The numbers of the Node services.
fn level_number(level: Level) -> u8 {
    match level {
        Level::TRACE => 10,
        Level::DEBUG => 20,
        Level::INFO => 30,
        Level::WARN => 40,
        Level::ERROR => 50,
    }
}

/// The time in UTC with milliseconds, like `2026-12-31T23:59:59.000Z`.
fn now() -> String {
    let form =
        format_description!("[year]-[month]-[day]T[hour]:[minute]:[second].[subsecond digits:3]Z");
    OffsetDateTime::now_utc().format(&form).unwrap_or_default()
}

/// Puts the fields of an event or of a span into a line.
struct Fields<'a>(&'a mut Map<String, Value>);

impl Fields<'_> {
    fn add(&mut self, field: &Field, value: Value) {
        self.0.insert(field.name().to_string(), value);
    }

    /// The message stays a text. Any other JSON object or list is written nested.
    fn add_text(&mut self, field: &Field, text: String) {
        if field.name() == "message" {
            self.0.insert("msg".to_string(), Value::from(text));
            return;
        }
        match read_json(&text) {
            Some(json) => self.add(field, json),
            None => self.add(field, Value::from(text)),
        }
    }
}

impl Visit for Fields<'_> {
    fn record_str(&mut self, field: &Field, value: &str) {
        self.add_text(field, value.to_string());
    }

    fn record_debug(&mut self, field: &Field, value: &dyn fmt::Debug) {
        self.add_text(field, format!("{value:?}"));
    }

    fn record_error(&mut self, field: &Field, error: &(dyn Error + 'static)) {
        let causes: Vec<String> = iter::successors(error.source(), |cause| (*cause).source())
            .map(ToString::to_string)
            .collect();
        self.add(
            field,
            json!({ "message": error.to_string(), "causes": causes }),
        );
    }

    fn record_bool(&mut self, field: &Field, value: bool) {
        self.add(field, Value::from(value));
    }

    fn record_i64(&mut self, field: &Field, value: i64) {
        self.add(field, Value::from(value));
    }

    fn record_u64(&mut self, field: &Field, value: u64) {
        self.add(field, Value::from(value));
    }

    fn record_f64(&mut self, field: &Field, value: f64) {
        self.add(field, Value::from(value));
    }
}
