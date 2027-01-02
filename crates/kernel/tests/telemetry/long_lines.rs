//! A long line stays whole in the log and goes out short: the queue of the exporter counts lines
//! and not bytes, and a stranger writes the query and the headers of a request.

use std::io;
use std::time::SystemTime;

use axum::Router;
use axum::body::Body;
use axum::extract::Request;
use axum::routing::get;
use kernel::http::{ServiceOptions, create_service};
use kernel::logging::create_logger;
use kernel::telemetry::start_telemetry;
use opentelemetry::logs::Severity;
use serde_json::{Map, Value};
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;
use tower::ServiceExt;

use crate::collector::{Collector, env};
use crate::logging_otlp::{field, text};
use crate::memory::sent_by;
use crate::telemetry::{CHILD, block_on, in_a_child};

/// The longest line, in bytes and without its line break, that goes out with its fields.
const LIMIT: usize = 8_192;
/// How many characters of its message a longer line keeps.
const MESSAGE: usize = 1_000;

#[test]
fn a_request_with_a_long_query_goes_out_without_its_fields() {
    let names: Vec<String> = (0..1_500).map(|number| format!("n{number}")).collect();
    let path = format!("/orders/1?{}", names.join("&"));
    let sent = sent_by("info", async || {
        let routes = Router::new().route("/orders/{id}", get(async || "an order"));
        let app = create_service(ServiceOptions::new(async || true), routes);
        let request = Request::get(&path).body(Body::empty());
        let request = request.expect("the request is valid");
        let answer = app.oneshot(request).await.expect("the router answers");
        assert_eq!(answer.status(), 200);
    });

    // The log has all of it.
    let line = sent.line("request completed");
    assert!(line.to_string().len() > LIMIT);
    assert_eq!(line["req"]["url"], path);
    let query = line["req"]["query"].as_object().expect("it has the query");
    assert_eq!(query.len(), names.len());
    assert_eq!(line["res"]["statusCode"], 200);

    assert_eq!((sent.records.len(), sent.spans.len()), (1, 1));
    let record = &sent.records[0];
    assert_eq!(text(record.body()), Some("request completed"));
    assert_eq!(record.severity_number(), Some(Severity::Info));
    assert_eq!(record.severity_text(), Some("info"));
    let time = line["time"].as_str().expect("the line has its time");
    let time = OffsetDateTime::parse(time, &Rfc3339).expect("this is a time");
    assert_eq!(record.timestamp(), Some(SystemTime::from(time)));
    let trace = record.trace_context().expect("it has a trace");
    let span = &sent.spans[0].span_context;
    assert_eq!(
        (trace.trace_id, trace.span_id),
        (span.trace_id(), span.span_id())
    );
    assert_eq!(names_of_fields(record), [""; 0], "fields of a long line");
}

#[test]
fn a_line_on_the_limit_keeps_its_fields_and_one_byte_more_loses_them() {
    // Longer than what a long line keeps: on the limit the message is whole too. It has more bytes
    // than characters, and the bytes count.
    let message = "\u{f1}".repeat(MESSAGE + 1);
    let write = |filler: &str| tracing::info!(filler, orderId = "o-1", "{message}");
    let empty = sent_by("info", async || write(""));
    let room = LIMIT - empty.lines[0].to_string().len();
    let sent = sent_by("info", async || {
        write(&"f".repeat(room));
        write(&"f".repeat(room + 1));
    });
    let lengths: Vec<usize> = sent.lines.iter().map(|l| l.to_string().len()).collect();
    assert_eq!(lengths, [LIMIT, LIMIT + 1]);

    let [on, over] = &sent.records[..] else {
        panic!("{} records", sent.records.len());
    };
    assert_eq!(text(on.body()), Some(message.as_str()));
    assert_eq!(text(field(on, "orderId")), Some("o-1"));
    assert_eq!(text(field(on, "filler")), Some("f".repeat(room).as_str()));
    assert_eq!(names_of_fields(over), [""; 0], "fields of a long line");
    assert_eq!(text(over.body()), Some("\u{f1}".repeat(MESSAGE).as_str()));
}

#[test]
fn a_long_message_goes_out_with_its_first_1000_characters() {
    // One, two and four bytes for a character, and each place has a text of its own.
    for word in ["table", "caf\u{e9} \u{f1}", "\u{1f377}\u{1f377}"] {
        let message: Vec<String> = (0..2_000).map(|n| format!("{word} {n}")).collect();
        let message = message.join(" ");
        let sent = sent_by("info", async || tracing::warn!("{message}"));
        assert_eq!(sent.lines[0]["msg"], message);
        let [record] = &sent.records[..] else {
            panic!("{} records", sent.records.len());
        };
        let start: String = message.chars().take(MESSAGE).collect();
        let body = text(record.body()).expect("it has a message");
        let length = body.chars().count();
        assert!(body == start, "{length} characters of {word:?}");
        assert_eq!(record.severity_number(), Some(Severity::Warn));
    }
}

// a collector that hangs, and more requests than the queue of 2,048 lines holds
#[test]
fn long_lines_do_not_fill_the_memory() {
    let Some(endpoint) = std::env::var_os(CHILD) else {
        let collector = Collector::silent();
        let name = "long_lines::long_lines_do_not_fill_the_memory";
        let output = in_a_child(name, &collector.endpoint, &[]);
        let grown = output.lines().find_map(|l| l.strip_prefix("grown kB: "));
        let grown = grown.expect("the child says how much it took");
        let grown: u64 = grown.parse().expect("this is a number");
        assert!(grown < 50_000, "{grown} kB for lines that wait");
        return;
    };
    let endpoint = endpoint.into_string().expect("the endpoint is text");
    // Many names take the most: each one becomes a text and a value of its own.
    let names = (0..1_300).map(|number| (format!("n{number}"), Value::from("")));
    let query = Value::Object(names.collect::<Map<String, Value>>()).to_string();
    assert!(query.len() > LIMIT * 3 / 2);
    // The log itself keeps nothing here.
    let logger = create_logger("info", io::sink);
    tracing::dispatcher::with_default(&logger, || {
        block_on(async {
            let telemetry = start_telemetry("venue", &env(&endpoint)).expect("it starts");
            let before = peak_memory();
            // As with a request, the span has the text for each of its lines.
            let _span = tracing::info_span!("request", query).entered();
            for _ in 0..2_100 {
                tracing::info!("a long line");
            }
            println!("\ngrown kB: {}", peak_memory() - before);
            // Its end would wait for the collector.
            std::mem::forget(telemetry);
        });
    });
}

fn names_of_fields(record: &opentelemetry_sdk::logs::SdkLogRecord) -> Vec<&str> {
    record
        .attributes_iter()
        .map(|(name, _)| name.as_str())
        .collect()
}

/// The largest memory that this process ever had, in kB.
fn peak_memory() -> u64 {
    let status = std::fs::read_to_string("/proc/self/status").expect("Linux has this file");
    let line = status.lines().find_map(|line| line.strip_prefix("VmHWM:"));
    let peak = line.expect("the peak has a line").trim();
    let peak = peak.trim_end_matches(" kB").parse();
    peak.expect("this is a number")
}
