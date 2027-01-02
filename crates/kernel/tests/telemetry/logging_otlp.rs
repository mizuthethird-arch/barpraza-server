//! The cases of logging-otlp.test.ts. Each line goes to the log and, scrubbed, to the collector.

use std::time::{Duration, SystemTime};

use opentelemetry::Context;
use opentelemetry::logs::{AnyValue, Severity};
use opentelemetry::trace::{SpanContext, SpanId, TraceContextExt, TraceFlags, TraceId, TraceState};
use opentelemetry_sdk::logs::SdkLogRecord;
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;

use crate::memory::sent_by;

#[test]
fn log_lines_sent_to_opentelemetry_emits_each_line_with_its_message_severity_and_fields() {
    let sent = sent_by("info", async || {
        tracing::warn!(orderId = "o-1", "late order");
    });
    let [record] = &sent.records[..] else {
        panic!("{} records", sent.records.len());
    };
    assert_eq!(text(record.body()), Some("late order"));
    assert_eq!(record.severity_number(), Some(Severity::Warn));
    assert_eq!(record.severity_text(), Some("warn"));
    assert_eq!(text(field(record, "orderId")), Some("o-1"));
    let time = record.timestamp().expect("the record has its time");
    let age = SystemTime::now().duration_since(time);
    let age = age.expect("the record is from before");
    assert!(age < Duration::from_secs(60), "{age:?}");
    // The line has milliseconds. The moment of the export is a little later.
    let of_line = sent.lines[0]["time"]
        .as_str()
        .expect("the line has its time");
    let of_line = OffsetDateTime::parse(of_line, &Rfc3339).expect("this is a time");
    assert_eq!(time, SystemTime::from(of_line));
    // These three are no fields: the record has its own places for them.
    for name in ["msg", "level", "time"] {
        assert!(field(record, name).is_none(), "{name}");
    }
}

#[test]
fn log_lines_sent_to_opentelemetry_uses_an_empty_body_for_a_line_without_a_message() {
    let sent = sent_by("info", async || tracing::info!(orderId = "o-1"));
    assert_eq!(sent.records.len(), 1);
    assert_eq!(text(sent.records[0].body()), Some(""));
}

// OpenTelemetry has no null and no whole number of this size
#[test]
fn a_value_without_a_form_in_opentelemetry_does_not_lose_the_record() {
    let sent = sent_by("info", async || {
        tracing::info!(size = u64::MAX, orderId = "o-1", "a large number");
        let order = serde_json::json!({ "table": null });
        tracing::info!(%order, orderId = "o-1", "a null");
    });
    assert_eq!(sent.lines[0]["size"], u64::MAX);
    assert!(sent.lines[1]["order"]["table"].is_null());
    let bodies: Vec<_> = sent.records.iter().map(|r| text(r.body())).collect();
    assert_eq!(bodies, [Some("a large number"), Some("a null")]);
    for (record, name) in sent.records.iter().zip(["size", "order"]) {
        assert!(field(record, name).is_some(), "{record:?}");
        assert_eq!(text(field(record, "orderId")), Some("o-1"));
    }
}

// tracing has no level `fatal`
#[test]
fn log_lines_sent_to_opentelemetry_maps_the_level_to_its_opentelemetry_severity() {
    let sent = sent_by("trace", async || {
        tracing::trace!("x");
        tracing::debug!("x");
        tracing::info!("x");
        tracing::warn!("x");
        tracing::error!("x");
    });
    let rows = [
        ("trace", 10, Severity::Trace),
        ("debug", 20, Severity::Debug),
        ("info", 30, Severity::Info),
        ("warn", 40, Severity::Warn),
        ("error", 50, Severity::Error),
    ];
    assert_eq!(sent.records.len(), rows.len());
    for ((record, line), (name, level, severity)) in sent.records.iter().zip(&sent.lines).zip(rows)
    {
        assert_eq!(line["level"], level, "{name}");
        assert_eq!(record.severity_number(), Some(severity), "{name}");
        assert_eq!(record.severity_text(), Some(name));
    }
}

#[test]
fn log_lines_sent_to_opentelemetry_keeps_the_active_trace_on_the_record() {
    let trace_id = TraceId::from(7);
    let span = SpanContext::new(
        trace_id,
        SpanId::from(9),
        TraceFlags::SAMPLED,
        true,
        TraceState::default(),
    );
    let sent = sent_by("info", async || {
        let _active = Context::new().with_remote_span_context(span).attach();
        tracing::info!("inside");
    });
    assert_eq!(sent.records.len(), 1);
    let trace = sent.records[0].trace_context().expect("it has a trace");
    assert_eq!((trace.trace_id, trace.span_id), (trace_id, SpanId::from(9)));
}

#[test]
fn log_lines_sent_to_opentelemetry_still_writes_the_line_to_the_destination_and_keeps_redacting_secrets()
 {
    let sent = sent_by("info", async || {
        tracing::info!(password = "leak-me", "hello Bearer leak-me");
    });
    assert_eq!(sent.lines.len(), 1);
    assert_eq!(sent.lines[0]["password"], "[REDACTED]");
    assert_eq!(sent.records.len(), 1);
    assert_eq!(
        text(field(&sent.records[0], "password")),
        Some("[REDACTED]")
    );
    let all = format!("{:?}", sent.records);
    assert!(!all.contains("leak-me"), "{all}");
}

#[test]
fn a_line_below_the_level_goes_nowhere() {
    let sent = sent_by("warn", async || {
        tracing::info!("not written");
        tracing::warn!("written");
    });
    assert_eq!(sent.lines.len(), 1);
    assert_eq!(sent.records.len(), 1);
    assert_eq!(text(sent.records[0].body()), Some("written"));
}

pub fn field<'a>(record: &'a SdkLogRecord, name: &str) -> Option<&'a AnyValue> {
    let mut fields = record.attributes_iter();
    let (_, value) = fields.find(|(key, _)| key.as_str() == name)?;
    Some(value)
}

pub fn text(value: Option<&AnyValue>) -> Option<&str> {
    match value? {
        AnyValue::String(text) => Some(text.as_str()),
        other => panic!("this is no text: {other:?}"),
    }
}
