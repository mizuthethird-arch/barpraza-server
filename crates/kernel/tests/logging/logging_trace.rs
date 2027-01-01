//! The cases of logging-trace.test.ts.

use opentelemetry::Context;
use opentelemetry::trace::{SpanContext, SpanId, TraceContextExt, TraceFlags, TraceId, TraceState};

use crate::capture::log_of;

pub const TRACE_ID: &str = "4bf92f3577b34da6a3ce929d0e0e4736";
pub const SPAN_ID: &str = "00f067aa0ba902b7";

// trace ids in log lines > adds trace_id and span_id of the active span
#[test]
fn trace_ids_in_log_lines_adds_trace_id_and_span_id_of_the_active_span() {
    let output = log_of(|| in_active_span(|| tracing::info!("inside")));

    let line = output.line("inside");
    assert_eq!(line["trace_id"], TRACE_ID);
    assert_eq!(line["span_id"], SPAN_ID);
}

// trace ids in log lines > adds nothing when no span is active
#[test]
fn trace_ids_in_log_lines_adds_nothing_when_no_span_is_active() {
    let output = log_of(|| tracing::info!("outside"));

    let line = output.line("outside");
    assert_eq!(line.get("trace_id"), None);
    assert_eq!(line.get("span_id"), None);
}

// two spans after each other; a span that is not sampled has its ids too
#[test]
fn each_line_has_the_ids_of_its_own_span() {
    let other_trace = "0af7651916cd43dd8448eb211c80319c";
    let other_span = "b7ad6b7169203331";
    let output = log_of(|| {
        in_active_span(|| tracing::info!("sampled"));
        in_span(other_trace, other_span, TraceFlags::NOT_SAMPLED, || {
            tracing::info!("not sampled");
        });
    });

    let rows = [
        ("sampled", TRACE_ID, SPAN_ID),
        ("not sampled", other_trace, other_span),
    ];
    for (msg, trace_id, span_id) in rows {
        let line = output.line(msg);
        assert_eq!(line["trace_id"], trace_id, "{msg}");
        assert_eq!(line["span_id"], span_id, "{msg}");
    }
}

/// Runs `work` while the OpenTelemetry span with the two ids is active.
pub fn in_active_span<T>(work: impl FnOnce() -> T) -> T {
    in_span(TRACE_ID, SPAN_ID, TraceFlags::SAMPLED, work)
}

fn in_span<T>(trace_id: &str, span_id: &str, flags: TraceFlags, work: impl FnOnce() -> T) -> T {
    let span = SpanContext::new(
        TraceId::from_hex(trace_id).expect("the trace id is valid"),
        SpanId::from_hex(span_id).expect("the span id is valid"),
        flags,
        true,
        TraceState::default(),
    );
    let _active = Context::new().with_remote_span_context(span).attach();
    work()
}
