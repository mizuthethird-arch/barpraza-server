//! Log lines in JSON, and the layer that writes one line for each request.

use std::error::Error;
use std::fmt;
use std::io::Write;
use std::iter;
use std::time::Instant;

use axum::extract::Request;
use axum::http::{HeaderMap, HeaderName, HeaderValue};
use axum::middleware::Next;
use axum::response::Response;
use opentelemetry::Context as TraceContext;
use opentelemetry::trace::TraceContextExt;
use serde_json::{Map, Value, json};
use time::OffsetDateTime;
use time::macros::format_description;
use tracing::field::{Field, Visit};
use tracing::span::{Attributes, Id, Record};
use tracing::{Dispatch, Event, Instrument, Level, Subscriber};
use tracing_subscriber::Registry;
use tracing_subscriber::filter::LevelFilter;
use tracing_subscriber::fmt::MakeWriter;
use tracing_subscriber::layer::{Context, Layer, SubscriberExt};
use tracing_subscriber::registry::LookupSpan;
use uuid::Uuid;

use crate::redact::REDACTED;
use crate::scrub::{is_secret_query_name, percent_decoded, scrub_value};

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

const REQUEST_ID: HeaderName = HeaderName::from_static("x-request-id");

/// A logger that writes one JSON object per line to `output`, without secrets.
///
/// `level` is a value of LOG_LEVEL. A line has `level` (10 to 50), `time`, `msg`, the fields of the
/// event and of its spans, and `trace_id` and `span_id` while an OpenTelemetry span is active.
/// A field whose text is a JSON object or list is written as that object or list.
/// An error is written as `{ message, causes }`.
pub fn create_logger<W>(level: &str, output: W) -> Dispatch
where
    W: for<'a> MakeWriter<'a> + Send + Sync + 'static,
{
    let lines = JsonLines { output }.with_filter(level_filter(level));
    Dispatch::new(Registry::default().with(lines))
}

/// The layer around all routes, for `axum::middleware::from_fn`: the request id, the span of the
/// request, the security headers and the line `request completed` or `request errored` with
/// `req` { id, method, url, query, headers }, `res` { statusCode, headers } and `responseTime` in ms.
pub async fn request_log(request: Request, next: Next) -> Response {
    let started = Instant::now();
    let id = request_id(request.headers());
    // The level `error` keeps the span, and so `req`, on every line that is written.
    let span = tracing::error_span!("request", req = %request_facts(&id, &request));

    let mut response = next.run(request).instrument(span.clone()).await;

    set_answer_headers(response.headers_mut(), &id);
    let milliseconds = started.elapsed().as_secs_f64() * 1000.0;
    span.in_scope(|| log_answer(&response, milliseconds));
    response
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
        let value = if is_secret_query_name(&name) {
            REDACTED.to_string()
        } else {
            percent_decoded(value)
        };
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
    let joined = match facts.get(&name).and_then(Value::as_str) {
        Some(earlier) => format!("{earlier}, {value}"),
        None => value,
    };
    facts.insert(name, Value::from(joined));
}

/// The id, and the security headers that the route did not set itself.
fn set_answer_headers(headers: &mut HeaderMap, id: &str) {
    if let Ok(id) = HeaderValue::from_str(id) {
        headers.insert(REQUEST_ID, id);
    }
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
    if status.is_server_error() {
        tracing::error!(%res, responseTime = milliseconds, "request errored");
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

        let text = format!("{}\n", scrub_value(Value::Object(line)));
        // A logger has nowhere to report that it cannot write.
        let _ = self.output.make_writer().write_all(text.as_bytes());
    }
}

/// What every line has: its level, its time, a message and the ids of the active trace.
fn add_line_facts(line: &mut Map<String, Value>, level: Level) {
    line.insert("level".to_string(), Value::from(level_number(level)));
    line.insert("time".to_string(), Value::from(now()));
    line.entry("msg").or_insert(Value::from(""));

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
        match serde_json::from_str::<Value>(&text) {
            Ok(json) if json.is_object() || json.is_array() => self.add(field, json),
            _ => self.add(field, Value::from(text)),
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
