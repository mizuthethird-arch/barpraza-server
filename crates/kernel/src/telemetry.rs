//! Sends spans, metrics and log lines to the collector.

use std::collections::HashMap;
use std::sync::{Arc, PoisonError, RwLock};
use std::thread;
use std::time::{Duration, SystemTime};

use axum::extract::{MatchedPath, Request};
use axum::http::{Method, StatusCode};
use opentelemetry::logs::{AnyValue, LogRecord, Logger, LoggerProvider, Severity};
use opentelemetry::metrics::{Histogram, Meter, MeterProvider};
use opentelemetry::propagation::TextMapPropagator;
use opentelemetry::trace::{SpanKind, Status, TraceContextExt, Tracer, TracerProvider};
use opentelemetry::{Context, KeyValue};
use opentelemetry_otlp::{WithExportConfig, WithHttpConfig};
use opentelemetry_sdk::Resource;
use opentelemetry_sdk::logs::{LogExporter, SdkLogger, SdkLoggerProvider};
use opentelemetry_sdk::metrics::SdkMeterProvider;
use opentelemetry_sdk::metrics::exporter::PushMetricExporter;
use opentelemetry_sdk::propagation::TraceContextPropagator;
use opentelemetry_sdk::trace::{Sampler, SdkTracer, SdkTracerProvider, SpanExporter};
use reqwest::Url;
use reqwest::blocking::Client;
use reqwest::redirect::Policy;
use serde_json::{Map, Value};
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;
use tokio::sync::mpsc;
use tokio::time::timeout;

const ENDPOINT: &str = "OTEL_EXPORTER_OTLP_ENDPOINT";
/// The name under which the kernel makes its spans, metrics and records.
const SCOPE: &str = "kernel";
const EXPORT_LIMIT: Duration = Duration::from_secs(10);
const STOP_LIMIT: Duration = Duration::from_secs(5);
/// The longest line that goes out with its fields.
const MAX_LINE_BYTES: usize = 8_192;
/// How much of its message a longer line keeps.
const LONG_LINE_CHARACTERS: usize = 1_000;

/// The buckets of the semantic conventions, in seconds. Those of the SDK are for milliseconds.
const DURATION_BUCKETS: [f64; 14] = [
    0.005, 0.01, 0.025, 0.05, 0.075, 0.1, 0.25, 0.5, 0.75, 1.0, 2.5, 5.0, 7.5, 10.0,
];

static RUNNING: RwLock<Option<Arc<Export>>> = RwLock::new(None);

/// What the logger, the requests and the counters send with.
struct Export {
    tracer: SdkTracer,
    logger: SdkLogger,
    meter: Meter,
    durations: Histogram<f64>,
}

/// The running export. There is one for the process: the logger, `request_log` and the counters
/// find it by themselves, until `stop()`.
pub struct Telemetry {
    export: Arc<Export>,
    traces: SdkTracerProvider,
    metrics: SdkMeterProvider,
    logs: SdkLoggerProvider,
}

/// Starts the export to `OTEL_EXPORTER_OTLP_ENDPOINT` of `env`. None without that setting, and
/// with a log line when the export cannot start. Headers, queue sizes and the pause between two
/// exports are read from the process by the SDK itself.
pub fn start_telemetry(service_name: &str, env: &HashMap<String, String>) -> Option<Telemetry> {
    let endpoint = env.get(ENDPOINT).filter(|endpoint| !endpoint.is_empty())?;
    let telemetry = export_to(service_name, endpoint);
    if telemetry.is_none() {
        // Without the address: it can hold a password.
        tracing::warn!("no telemetry: check {ENDPOINT}, it must start with http://");
    }
    telemetry
}

fn export_to(service_name: &str, endpoint: &str) -> Option<Telemetry> {
    // The client has no TLS, so https would fail at each export.
    Url::parse(endpoint)
        .ok()
        .filter(|url| url.scheme() == "http")?;
    let base = endpoint.trim_end_matches('/');
    let client = http_client()?;

    let spans = opentelemetry_otlp::SpanExporter::builder()
        .with_http()
        .with_http_client(client.clone())
        .with_endpoint(format!("{base}/v1/traces"))
        .with_timeout(EXPORT_LIMIT)
        .build()
        .ok()?;
    let metrics = opentelemetry_otlp::MetricExporter::builder()
        .with_http()
        .with_http_client(client.clone())
        .with_endpoint(format!("{base}/v1/metrics"))
        .with_timeout(EXPORT_LIMIT)
        .build()
        .ok()?;
    let logs = opentelemetry_otlp::LogExporter::builder()
        .with_http()
        .with_http_client(client)
        .with_endpoint(format!("{base}/v1/logs"))
        .with_timeout(EXPORT_LIMIT)
        .build()
        .ok()?;
    Some(Telemetry::with_exporters(
        service_name,
        spans,
        metrics,
        logs,
    ))
}

/// Built on a plain thread: the blocking client panics inside of a tokio runtime.
/// It follows no redirect: what is sent belongs to this collector only.
fn http_client() -> Option<Client> {
    let client = Client::builder()
        .no_proxy()
        .redirect(Policy::none())
        .timeout(EXPORT_LIMIT);
    let thread = thread::Builder::new().spawn(|| client.build()).ok()?;
    thread.join().ok()?.ok()
}

impl Telemetry {
    /// Starts the export to these exporters, for example to some that keep everything in memory.
    pub fn with_exporters(
        service_name: &str,
        spans: impl SpanExporter + 'static,
        metrics: impl PushMetricExporter,
        logs: impl LogExporter + 'static,
    ) -> Self {
        // `builder()` would add what the variables of the process say.
        let resource = Resource::builder_empty()
            .with_service_name(service_name.to_string())
            .build();
        // Set here, because the SDK reads the sampler from the process too.
        let sampler = Sampler::ParentBased(Box::new(Sampler::AlwaysOn));
        let traces = SdkTracerProvider::builder()
            .with_resource(resource.clone())
            .with_sampler(sampler)
            .with_batch_exporter(spans)
            .build();
        let metrics = SdkMeterProvider::builder()
            .with_resource(resource.clone())
            .with_periodic_exporter(metrics)
            .build();
        let logs = SdkLoggerProvider::builder()
            .with_resource(resource)
            .with_batch_exporter(logs)
            .build();

        let meter = metrics.meter(SCOPE);
        let export = Arc::new(Export {
            tracer: traces.tracer(SCOPE),
            logger: logs.logger(SCOPE),
            durations: request_durations(&meter),
            meter,
        });
        set_running(Some(export.clone()));
        Self {
            export,
            traces,
            metrics,
            logs,
        }
    }

    /// Sends what is left and ends after 5 seconds at most, also when nobody answers.
    pub async fn stop(self) {
        let Self {
            export,
            traces,
            metrics,
            logs,
        } = self;
        if running().is_some_and(|running| Arc::ptr_eq(&running, &export)) {
            set_running(None);
        }

        // Plain threads, because the end of a tokio runtime waits for its blocking ones.
        let (done, mut all_done) = mpsc::channel::<()>(1);
        on_a_thread(&done, move || traces.shutdown_with_timeout(STOP_LIMIT));
        on_a_thread(&done, move || metrics.shutdown_with_timeout(STOP_LIMIT));
        on_a_thread(&done, move || logs.shutdown_with_timeout(STOP_LIMIT));
        drop(done);
        // Nothing is ever sent: the channel closes when the last thread has ended.
        let _ = timeout(STOP_LIMIT, all_done.recv()).await;
    }
}

/// Runs `work` on a thread that holds a copy of `done` until its end.
fn on_a_thread<T>(done: &mpsc::Sender<()>, work: impl FnOnce() -> T + Send + 'static) {
    let done = done.clone();
    let _ = thread::Builder::new().spawn(move || {
        work();
        drop(done);
    });
}

fn running() -> Option<Arc<Export>> {
    let running = RUNNING.read().unwrap_or_else(PoisonError::into_inner);
    running.clone()
}

fn set_running(export: Option<Arc<Export>>) {
    *RUNNING.write().unwrap_or_else(PoisonError::into_inner) = export;
}

fn request_durations(meter: &Meter) -> Histogram<f64> {
    meter
        .f64_histogram("http.server.request.duration")
        .with_unit("s")
        .with_description("Duration of HTTP server requests.")
        .with_boundaries(DURATION_BUCKETS.to_vec())
        .build()
}

/// A number that only grows, for example `bp.app.events`.
pub struct Counter {
    module: &'static str,
    name: &'static str,
    description: &'static str,
}

/// Each number of this counter has the label `module`. Without an export it counts nothing.
pub fn counter(module: &'static str, name: &'static str, description: &'static str) -> Counter {
    Counter {
        module,
        name,
        description,
    }
}

impl Counter {
    pub fn add(&self, number: u64, labels: &[(&'static str, &str)]) {
        let Some(export) = running() else {
            return;
        };
        let labels = labels
            .iter()
            .map(|(name, value)| KeyValue::new(*name, value.to_string()));
        let labels: Vec<KeyValue> = labels
            .chain([KeyValue::new("module", self.module)])
            .collect();
        // The SDK gives the same counter again for the same name and description.
        let counter = export.meter.u64_counter(self.name);
        let counter = counter.with_description(self.description).build();
        counter.add(number, &labels);
    }
}

/// The span and the number of one request.
pub(crate) struct RequestTrace {
    export: Arc<Export>,
    context: Context,
    /// The method and the route, for the span and for the number.
    labels: Vec<KeyValue>,
}

impl RequestTrace {
    /// Opens the span under the `traceparent` of the caller. None without an export.
    pub(crate) fn start(request: &Request) -> Option<Self> {
        let export = running()?;
        let method = method_label(request.method());
        let route = request.extensions().get::<MatchedPath>();

        let mut name = method.to_string();
        let mut labels = vec![KeyValue::new("http.request.method", method)];
        // Without a route the path stays out: it can hold anything.
        if let Some(route) = route {
            name = format!("{method} {}", route.as_str());
            labels.push(KeyValue::new("http.route", route.as_str().to_string()));
        }

        let span = export
            .tracer
            .span_builder(name)
            .with_kind(SpanKind::Server)
            .with_attributes(labels.clone());
        let parent = caller_context(request);
        let context = parent.with_span(span.start_with_context(&export.tracer, &parent));
        Some(Self {
            export,
            context,
            labels,
        })
    }

    /// The context in which the span is the active one.
    pub(crate) fn context(&self) -> Context {
        self.context.clone()
    }

    /// Ends the span and counts the request.
    pub(crate) fn end(&self, status: StatusCode, took: Duration) {
        let label = KeyValue::new("http.response.status_code", i64::from(status.as_u16()));
        let span = self.context.span();
        span.set_attribute(label.clone());
        if status.is_server_error() {
            span.set_status(Status::error(""));
        }
        span.end();

        let mut labels = self.labels.clone();
        labels.push(label);
        self.export.durations.record(took.as_secs_f64(), &labels);
    }

    /// Ends the span of a request without an answer. It has no status, so it is not counted.
    pub(crate) fn end_without_answer(&self) {
        self.context.span().end();
    }
}

/// Any word is a method in HTTP, so all unknown ones share one label.
fn method_label(method: &Method) -> &'static str {
    match method.as_str() {
        "CONNECT" => "CONNECT",
        "DELETE" => "DELETE",
        "GET" => "GET",
        "HEAD" => "HEAD",
        "OPTIONS" => "OPTIONS",
        "PATCH" => "PATCH",
        "POST" => "POST",
        "PUT" => "PUT",
        "TRACE" => "TRACE",
        _ => "_OTHER",
    }
}

/// The span of the caller from a valid `traceparent`, else an empty context. `tracestate` is free
/// text of the caller and would go to the collector with the span, so it is left out.
fn caller_context(request: &Request) -> Context {
    let header = request.headers().get("traceparent");
    let header = header.and_then(|value| value.to_str().ok());
    // The SDK takes a trace id that is too short, and fills it up.
    let header = header.filter(|header| has_traceparent_form(header));
    let header = header.unwrap_or_default().to_string();
    let headers = HashMap::from([("traceparent".to_string(), header)]);
    TraceContextPropagator::new().extract_with_context(&Context::new(), &headers)
}

/// Hexadecimal digits in the form 2-32-16-2.
fn has_traceparent_form(text: &str) -> bool {
    text.len() == 55
        && text.bytes().enumerate().all(|(at, byte)| match at {
            2 | 35 | 52 => byte == b'-',
            _ => byte.is_ascii_hexdigit(),
        })
}

/// Gives a finished line to the export. The logger calls it with the line after the scrub and its
/// length in bytes as text.
///
/// A line over `MAX_LINE_BYTES` goes out with its level, its time and the start of its message, and
/// without fields: the queue of the SDK counts lines and not bytes, and a stranger can fill the
/// fields with the query and the headers of a request.
pub(crate) fn send_line(line: &Value, length: usize) {
    let (Some(export), Some(line)) = (running(), line.as_object()) else {
        return;
    };
    let mut record = export.logger.create_log_record();
    if let Some((severity, name)) = severity(line) {
        record.set_severity_number(severity);
        record.set_severity_text(name);
    }
    if let Some(time) = line_time(line) {
        record.set_timestamp(time);
    }
    if length > MAX_LINE_BYTES {
        let message = line["msg"].as_str().unwrap_or_default();
        let start: String = message.chars().take(LONG_LINE_CHARACTERS).collect();
        record.set_body(AnyValue::from(start));
    } else {
        record.set_body(attribute(&line["msg"]));
        let fields = line
            .iter()
            .filter(|(name, _)| !["level", "msg", "time"].contains(&name.as_str()));
        record.add_attributes(fields.map(|(name, value)| (name.clone(), attribute(value))));
    }
    // It adds the active trace by itself.
    export.logger.emit(record);
}

fn severity(line: &Map<String, Value>) -> Option<(Severity, &'static str)> {
    match line.get("level")?.as_u64()? {
        10 => Some((Severity::Trace, "trace")),
        20 => Some((Severity::Debug, "debug")),
        30 => Some((Severity::Info, "info")),
        40 => Some((Severity::Warn, "warn")),
        50 => Some((Severity::Error, "error")),
        _ => None,
    }
}

fn line_time(line: &Map<String, Value>) -> Option<SystemTime> {
    let time = line.get("time")?.as_str()?;
    OffsetDateTime::parse(time, &Rfc3339).ok().map(Into::into)
}

/// A value of a line in the form of OpenTelemetry, which has no null.
fn attribute(value: &Value) -> AnyValue {
    match value {
        Value::Null => AnyValue::from("null"),
        Value::Bool(value) => AnyValue::from(*value),
        Value::Number(number) => match number.as_i64() {
            Some(whole) => AnyValue::from(whole),
            None => AnyValue::from(number.as_f64().unwrap_or_default()),
        },
        Value::String(text) => AnyValue::from(text.clone()),
        Value::Array(values) => values.iter().map(attribute).collect(),
        Value::Object(fields) => fields
            .iter()
            .map(|(name, value)| (name.clone(), attribute(value)))
            .collect(),
    }
}
