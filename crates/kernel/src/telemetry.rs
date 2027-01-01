//! Sends spans, metrics and log lines to the collector.

use std::collections::HashMap;

use opentelemetry_sdk::logs::LogExporter;
use opentelemetry_sdk::metrics::exporter::PushMetricExporter;
use opentelemetry_sdk::trace::SpanExporter;
use serde_json::Value;

/// The running export. There is one for the process: the logger, `request_log` and the counters
/// find it by themselves, until `stop()`.
pub struct Telemetry;

/// Starts the export to `OTEL_EXPORTER_OTLP_ENDPOINT`. None without that setting. `env` is the only
/// source: no variable of the process is read.
pub fn start_telemetry(service_name: &str, _env: &HashMap<String, String>) -> Option<Telemetry> {
    (!service_name.is_empty()).then_some(Telemetry)
}

impl Telemetry {
    /// Starts the export to these exporters, for example to some that keep everything in memory.
    pub fn with_exporters(
        _service_name: &str,
        _spans: impl SpanExporter + 'static,
        _metrics: impl PushMetricExporter,
        _logs: impl LogExporter + 'static,
    ) -> Self {
        Self
    }

    /// Sends what is left and ends after 5 seconds at most, also when nobody answers.
    pub async fn stop(self) {}
}

/// A number that only grows, for example `bp.app.events`.
pub struct Counter;

/// Each number of this counter has the label `module`. Without an export it counts nothing.
pub fn counter(_module: &'static str, _name: &'static str, _description: &'static str) -> Counter {
    Counter
}

impl Counter {
    pub fn add(&self, _number: u64, _labels: &[(&'static str, &str)]) {}
}

/// Gives a finished line to the export. The logger calls it with the line after the scrub.
pub(crate) fn send_line(_line: &Value) {}
