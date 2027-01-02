//! The cases of telemetry.test.ts, the counter, and a collector that is gone.

use std::collections::HashMap;
use std::io::stdout;
use std::process::Command;
use std::time::{Duration, Instant};

use kernel::logging::create_logger;
use kernel::telemetry::{counter, start_telemetry};

use crate::collector::{Collector, env, refusing};
use crate::memory::{sent_by, with_log};
use crate::requests::send;

/// Set for a process that `in_a_child` starts: the endpoint for the test.
pub const CHILD: &str = "TELEMETRY_TEST_CHILD";

#[test]
fn starttelemetry_does_nothing_when_otel_exporter_otlp_endpoint_is_not_set() {
    assert!(start_telemetry("venue", &HashMap::new()).is_none());
    assert!(start_telemetry("venue", &env("")).is_none());
}

#[test]
fn starttelemetry_starts_the_sdk_with_the_service_name_and_stops_it() {
    let collector = Collector::start();
    with_log("info", async || {
        let telemetry = start_telemetry("venue", &collector.env()).expect("it starts");
        send("GET", "/orders/1", &[]).await;
        telemetry.stop().await;
    });
    // Nothing waited for its time: `stop()` has sent everything.
    let paths = ["/v1/logs", "/v1/metrics", "/v1/traces"];
    assert_eq!(collector.paths(), paths);
    for path in paths {
        let got = collector.got(path);
        assert!(got.contains("service.name"), "{path}: {got}");
        assert!(got.contains("venue"), "{path}: {got}");
    }
    assert!(collector.got("/v1/logs").contains("request completed"));
}

#[test]
fn starttelemetry_uses_the_otlp_trace_exporter_when_no_span_processor_is_given() {
    for slash in ["", "/"] {
        let collector = Collector::start();
        with_log("info", async || {
            let endpoint = format!("{}{slash}", collector.endpoint);
            let telemetry = start_telemetry("venue", &env(&endpoint)).expect("it starts");
            send("GET", "/orders/1", &[]).await;
            telemetry.stop().await;
        });
        let got = collector.got("/v1/traces");
        assert!(got.contains("GET /orders/{id}"), "{slash:?}: {got}");
    }
}

// two in one process: a test, or a server that starts again
#[test]
fn stop_of_a_replaced_export_leaves_the_new_one_running() {
    let (old, new) = (Collector::start(), Collector::start());
    with_log("info", async || {
        let replaced = start_telemetry("venue", &old.env()).expect("it starts");
        let telemetry = start_telemetry("venue", &new.env()).expect("it starts");
        replaced.stop().await;
        send("GET", "/orders/1", &[]).await;
        telemetry.stop().await;
    });
    assert!(new.got("/v1/traces").contains("GET /orders/{id}"));
    assert!(!old.got("/v1/traces").contains("GET /orders/{id}"));
}

// the old names do not exist here, whatever the variable of the Node services says
#[test]
fn starttelemetry_asks_for_the_stable_http_metric_names_unless_the_service_chose_otherwise() {
    for choice in [None, Some("http"), Some("http/dup")] {
        let collector = Collector::start();
        with_log("info", async || {
            let mut env = collector.env();
            if let Some(choice) = choice {
                let name = "OTEL_SEMCONV_STABILITY_OPT_IN".to_string();
                env.insert(name, choice.to_string());
            }
            let telemetry = start_telemetry("venue", &env).expect("it starts");
            send("GET", "/orders/1", &[]).await;
            telemetry.stop().await;
        });
        let got = collector.got("/v1/metrics");
        assert!(got.contains("http.server.request.duration"), "{choice:?}");
        assert!(!got.contains("http.server.duration"), "{choice:?}");
    }
}

#[test]
fn counter_adds_up_by_label() {
    // Without an export it does nothing.
    let early = counter("reports", "bp.app.events", "Events of the apps");
    early.add(100, &[("name", "early")]);

    let sent = sent_by("info", async || {
        let events = counter("reports", "bp.app.events", "Events of the apps");
        events.add(2, &[("name", "menu_view")]);
        events.add(3, &[("name", "menu_view")]);
        events.add(1, &[("name", "order_sent")]);
        // A module makes its counter before the server starts the export.
        early.add(4, &[("name", "early")]);
        // The same name in another module is another number.
        counter("growth", "bp.app.events", "Events of the apps").add(7, &[("name", "menu_view")]);
    });
    let mut found: Vec<(&str, &str, f64)> = sent
        .numbers_of("bp.app.events")
        .iter()
        .map(|n| {
            (
                n.labels["module"].as_str(),
                n.labels["name"].as_str(),
                n.sum,
            )
        })
        .collect();
    found.sort_by(|a, b| a.partial_cmp(b).expect("no number is NaN"));
    let expected = [
        ("growth", "menu_view", 7.0),
        ("reports", "early", 4.0),
        ("reports", "menu_view", 5.0),
        ("reports", "order_sent", 1.0),
    ];
    assert_eq!(found, expected);
}

#[test]
fn a_collector_that_is_gone_holds_nobody_up() {
    let silent = Collector::silent();
    for (name, endpoint) in [("refuses", refusing()), ("silent", silent.endpoint.clone())] {
        let mut stopping = Instant::now();
        with_log("info", async || {
            let telemetry = start_telemetry("venue", &env(&endpoint)).expect("it starts");
            let start = Instant::now();
            // More lines than any queue holds.
            for number in 0..10_000 {
                tracing::info!(number, "a line");
            }
            for _ in 0..20 {
                assert_eq!(send("GET", "/orders/1", &[]).await, 200);
            }
            let taken = start.elapsed();
            assert!(taken < Duration::from_secs(4), "{name}: {taken:?}");
            stopping = Instant::now();
            telemetry.stop().await;
        });
        // With the end of the runtime, which waits for its blocking threads.
        let taken = stopping.elapsed();
        assert!(taken < Duration::from_secs(6), "{name}: {taken:?}");
    }
    assert!(!silent.paths().is_empty(), "nobody asked the silent one");
}

// the threads of the exporter have only the logger of the whole process
#[test]
fn a_failed_export_writes_no_line() {
    let Some(endpoint) = std::env::var_os(CHILD) else {
        // A collector that answers is asked too: an export must not write lines about itself.
        let collector = Collector::start();
        for endpoint in [refusing(), collector.endpoint.clone()] {
            let output = in_a_child("telemetry::a_failed_export_writes_no_line", &endpoint, &[]);
            let lines: Vec<&str> = output.lines().filter(|l| l.contains("\"msg\"")).collect();
            assert_eq!(lines.len(), 1, "{output}");
            assert!(lines[0].contains("the only line"), "{output}");
        }
        assert!(collector.got("/v1/logs").contains("the only line"));
        return;
    };
    let logger = create_logger("trace", stdout);
    tracing::dispatcher::set_global_default(logger).expect("there is no other logger");
    let endpoint = endpoint.into_string().expect("the endpoint is text");
    block_on(async {
        let telemetry = start_telemetry("venue", &env(&endpoint)).expect("it starts");
        tracing::info!("the only line");
        telemetry.stop().await;
    });
}

#[test]
fn the_variables_of_the_process_do_not_count() {
    let Some(endpoint) = std::env::var_os(CHILD) else {
        let (right, wrong) = (Collector::start(), Collector::start());
        let traces = format!("{}/v1/traces", wrong.endpoint);
        let variables = [
            ("OTEL_EXPORTER_OTLP_ENDPOINT", wrong.endpoint.as_str()),
            ("OTEL_EXPORTER_OTLP_TRACES_ENDPOINT", &traces),
            ("OTEL_SERVICE_NAME", "stranger"),
            ("OTEL_RESOURCE_ATTRIBUTES", "stranger=stranger"),
            ("OTEL_TRACES_SAMPLER", "always_off"),
            ("HTTP_PROXY", &wrong.endpoint),
            ("http_proxy", &wrong.endpoint),
            ("NO_PROXY", ""),
            ("no_proxy", ""),
        ];
        let name = "telemetry::the_variables_of_the_process_do_not_count";
        in_a_child(name, &right.endpoint, &variables);
        assert_eq!(wrong.paths(), [""; 0]);
        let got = right.got("/v1/traces");
        assert!(got.contains("GET /orders/{id}"), "{got}");
        assert!(got.contains("venue") && !got.contains("stranger"), "{got}");
        return;
    };
    let endpoint = endpoint.into_string().expect("the endpoint is text");
    assert!(start_telemetry("venue", &HashMap::new()).is_none());
    with_log("info", async || {
        let telemetry = start_telemetry("venue", &env(&endpoint)).expect("it starts");
        send("GET", "/orders/1", &[]).await;
        telemetry.stop().await;
    });
}

// a wrong setting must not stop the server from starting
#[test]
fn a_wrong_endpoint_does_not_panic() {
    let collector = Collector::start();
    for endpoint in ["nonsense", "http://", "http://[::1", "ftp://127.0.0.1:1"] {
        with_log("info", async || {
            if let Some(telemetry) = start_telemetry("venue", &env(endpoint)) {
                send("GET", "/orders/1", &[]).await;
                telemetry.stop().await;
            }
            // And a good one works afterwards.
            let telemetry = start_telemetry("venue", &collector.env()).expect("it starts");
            send("GET", "/orders/1", &[]).await;
            telemetry.stop().await;
        });
    }
    assert!(!collector.paths().is_empty());
}

// The client has no TLS, so each export would fail without a word.
#[test]
fn an_https_endpoint_starts_nothing_and_writes_one_warning() {
    let lines = with_log("info", async || {
        let env = env("https://otel:leak-me@collector.example:4318");
        assert!(start_telemetry("venue", &env).is_none());
    });
    let [line] = &lines[..] else {
        panic!("not one line: {lines:?}");
    };
    assert_eq!(line["level"], 40);
    let line = line.to_string();
    for part in ["leak-me", "collector.example", "otel:"] {
        assert!(!line.contains(part), "{part} in {line}");
    }
}

// the lines have what callers sent, and they belong to this collector only
#[test]
fn a_collector_that_sends_us_to_another_one_is_not_followed() {
    let other = Collector::start();
    let collector = Collector::redirecting(&other.endpoint);
    with_log("info", async || {
        let telemetry = start_telemetry("venue", &collector.env()).expect("it starts");
        send("GET", "/orders/1", &[]).await;
        telemetry.stop().await;
    });
    assert_eq!(collector.paths(), ["/v1/logs", "/v1/metrics", "/v1/traces"]);
    assert_eq!(other.paths(), [""; 0], "the other one got these");
}

/// Runs one test in a process of its own and gives its output.
pub fn in_a_child(test: &str, endpoint: &str, variables: &[(&str, &str)]) -> String {
    let output = Command::new(std::env::current_exe().expect("the program has a path"))
        .args(["--exact", test, "--nocapture"])
        .env(CHILD, endpoint)
        .envs(variables.iter().copied())
        .output()
        .expect("the test program starts");
    let text = String::from_utf8_lossy(&output.stdout) + String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{text}");
    assert!(text.contains("1 passed"), "the child ran no test: {text}");
    text.into_owned()
}

pub fn block_on(test: impl Future<Output = ()>) {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build();
    runtime.expect("the runtime starts").block_on(test);
}
