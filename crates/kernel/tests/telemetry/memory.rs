//! Exporters that keep everything in memory, and the log beside them.

use std::collections::BTreeMap;
use std::io;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use kernel::logging::create_logger;
use kernel::telemetry::Telemetry;
use opentelemetry_sdk::Resource;
use opentelemetry_sdk::error::OTelSdkResult;
use opentelemetry_sdk::logs::{LogBatch, LogExporter, SdkLogRecord};
use opentelemetry_sdk::metrics::Temporality;
use opentelemetry_sdk::metrics::data::{AggregatedMetrics, MetricData, ResourceMetrics};
use opentelemetry_sdk::metrics::exporter::PushMetricExporter;
use opentelemetry_sdk::trace::{SpanData, SpanExporter};
use serde_json::Value;
use tracing::dispatcher;

/// The export belongs to the whole process, so the tests take turns.
static TURN: Mutex<()> = Mutex::new(());

/// What left the process in one test.
#[derive(Default)]
pub struct Sent {
    pub spans: Vec<SpanData>,
    pub records: Vec<SdkLogRecord>,
    pub numbers: Vec<Number>,
    pub resource: String,
    /// The lines of the log.
    pub lines: Vec<Value>,
}

/// One data point: a counter with its sum, or a histogram with its count and its sum.
#[derive(Clone, Debug)]
pub struct Number {
    pub name: String,
    pub unit: String,
    pub labels: BTreeMap<String, String>,
    pub count: u64,
    pub sum: f64,
    /// The upper ends of the buckets. A counter has none.
    pub bounds: Vec<f64>,
}

impl Sent {
    pub fn numbers_of(&self, name: &str) -> Vec<&Number> {
        self.numbers.iter().filter(|n| n.name == name).collect()
    }

    /// The only line with this message.
    pub fn line(&self, msg: &str) -> &Value {
        let found: Vec<&Value> = self.lines.iter().filter(|l| l["msg"] == msg).collect();
        assert_eq!(found.len(), 1, "lines {msg:?} in {:?}", self.lines);
        found[0]
    }
}

/// Runs a test with the exporters in memory and gives what `stop()` has sent.
pub fn sent_by(level: &str, test: impl AsyncFnOnce()) -> Sent {
    let memory = Memory::default();
    let exporters = memory.clone();
    let lines = with_log(level, async move || {
        let (spans, metrics, logs) = (exporters.clone(), exporters.clone(), exporters);
        let telemetry = Telemetry::with_exporters("venue", spans, metrics, logs);
        test().await;
        telemetry.stop().await;
    });
    let mut sent = std::mem::take(&mut *lock(&memory.0));
    sent.lines = lines;
    sent
}

/// Runs a test with a log of its own and gives its lines.
pub fn with_log(level: &str, test: impl AsyncFnOnce()) -> Vec<Value> {
    let _turn = lock(&TURN);
    let log = Log::default();
    let writer = log.clone();
    let logger = create_logger(level, move || writer.clone());
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("the runtime starts");
    let limited = async { tokio::time::timeout(Duration::from_secs(60), test()).await };
    let result = dispatcher::with_default(&logger, || runtime.block_on(limited));
    result.expect("the test ends");

    let text = String::from_utf8_lossy(&lock(&log.0)).into_owned();
    text.lines()
        .map(|line| serde_json::from_str(line).expect("every line is JSON"))
        .collect()
}

#[derive(Clone, Default)]
struct Memory(Arc<Mutex<Sent>>);

impl std::fmt::Debug for Memory {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("Memory")
    }
}

impl SpanExporter for Memory {
    async fn export(&self, batch: Vec<SpanData>) -> OTelSdkResult {
        lock(&self.0).spans.extend(batch);
        Ok(())
    }

    fn set_resource(&mut self, resource: &Resource) {
        lock(&self.0).resource = format!("{resource:?}");
    }
}

impl LogExporter for Memory {
    async fn export(&self, batch: LogBatch<'_>) -> OTelSdkResult {
        let records = batch.iter().map(|(record, _)| record.clone());
        lock(&self.0).records.extend(records);
        Ok(())
    }
}

impl PushMetricExporter for Memory {
    async fn export(&self, metrics: &ResourceMetrics) -> OTelSdkResult {
        // Each export holds the sums since the start, so the last one counts.
        lock(&self.0).numbers = numbers_in(metrics);
        Ok(())
    }

    fn force_flush(&self) -> OTelSdkResult {
        Ok(())
    }

    fn shutdown_with_timeout(&self, _timeout: Duration) -> OTelSdkResult {
        Ok(())
    }

    fn temporality(&self) -> Temporality {
        Temporality::Cumulative
    }
}

fn numbers_in(metrics: &ResourceMetrics) -> Vec<Number> {
    let mut numbers = Vec::new();
    for metric in metrics.scope_metrics().flat_map(|scope| scope.metrics()) {
        let mut add = |labels: BTreeMap<String, String>, count, sum, bounds| {
            numbers.push(Number {
                name: metric.name().to_string(),
                unit: metric.unit().to_string(),
                labels,
                count,
                sum,
                bounds,
            });
        };
        match metric.data() {
            AggregatedMetrics::U64(MetricData::Sum(sum)) => {
                for point in sum.data_points() {
                    let value = u32::try_from(point.value()).expect("the number is small");
                    add(labels(point.attributes()), 1, f64::from(value), Vec::new());
                }
            }
            AggregatedMetrics::F64(MetricData::Histogram(histogram)) => {
                for point in histogram.data_points() {
                    let bounds = point.bounds().collect();
                    add(
                        labels(point.attributes()),
                        point.count(),
                        point.sum(),
                        bounds,
                    );
                }
            }
            other => panic!("{} has another kind: {other:?}", metric.name()),
        }
    }
    numbers
}

fn labels<'a>(
    labels: impl Iterator<Item = &'a opentelemetry::KeyValue>,
) -> BTreeMap<String, String> {
    labels
        .map(|label| (label.key.to_string(), label.value.to_string()))
        .collect()
}

#[derive(Clone, Default)]
struct Log(Arc<Mutex<Vec<u8>>>);

impl io::Write for Log {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        lock(&self.0).extend(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// The lock also after a test that failed while it held it.
pub fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}
