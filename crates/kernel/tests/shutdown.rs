//! The server stops in order: the cases of `shutdown.test.ts`, and rows that the original has not.

#[allow(dead_code)] // Each test program uses only a part of these.
mod common;
#[allow(dead_code)]
mod consumer_tools;
#[allow(dead_code)]
mod http_tools;
#[allow(dead_code)]
mod relay_tools;

use std::io::{BufRead, BufReader, Write};
use std::net::SocketAddr;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex, mpsc};
use std::time::Duration;

use axum::Router;
use axum::routing::post;
use common::{database, texts};
use consumer_tools::{Calls, SAVED, add, consumer_stage, held_subscriber, id, queue};
use http_tools::{ask, bare, run, run_within, send};
use kernel::db::create_pool;
use kernel::error::AppError;
use kernel::http::{RunningRequests, ServiceOptions, create_service};
use kernel::messaging::consumer::{Mode, consume};
use kernel::shutdown::{Shutdown, ShutdownOptions, Step, listen_for_shutdown};
use kernel::workers::lock;
use serde_json::Value;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{Notify, Semaphore, oneshot};
use tokio::time::{Instant, sleep};

/// Set in the second process of a test. It says what that one does.
const ROLE: &str = "SHUTDOWN_TEST_ROLE";
/// Longer than a child needs, shorter than a person waits.
const WAIT: Duration = Duration::from_secs(10);
/// What a step takes.
const A_MOMENT: Duration = Duration::from_millis(20);

/// The steps in their order. The log must name them with these words.
const STEPS: [&str; 5] = ["server", "requests", "worker", "pool", "telemetry"];
const SECRET: &str = "leak-me";

/// How a step ends badly.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Fault {
    Fails,
    Panics,
}

/// What happened, in its order.
#[derive(Clone, Default)]
struct Notes(Arc<Mutex<Vec<String>>>);

impl Notes {
    /// The log gets the same note, so that the place of the other lines is seen.
    fn add(&self, text: &str) {
        tracing::info!(note = text);
        lock(&self.0).push(text.to_string());
    }

    fn all(&self) -> Vec<String> {
        lock(&self.0).clone()
    }

    /// A step that takes this long, so that one that does not wait for it is seen.
    fn step(&self, name: &'static str, takes: Duration) -> Step {
        let notes = self.clone();
        Box::pin(async move {
            notes.add(name);
            sleep(takes).await;
            notes.add(&format!("{name} ended"));
            Ok(())
        })
    }

    fn bad_step(&self, name: &'static str, fault: Fault) -> Step {
        let notes = self.clone();
        Box::pin(async move {
            notes.add(name);
            sleep(A_MOMENT).await;
            match fault {
                Fault::Fails => Err(AppError::internal(format!("{name} is broken").into())),
                Fault::Panics => panic!("{SECRET}"),
            }
        })
    }

    /// A server with three workers and one pool. The exit is a note.
    fn options(&self) -> ShutdownOptions {
        let notes = self.clone();
        let step = |name| self.step(name, A_MOMENT);
        ShutdownOptions {
            server: step("server"),
            running_requests: RunningRequests::new(),
            workers: vec![step("worker"), step("worker"), step("worker")],
            pools: vec![step("pool")],
            telemetry: Some(step("telemetry")),
            exit: Some(Box::new(move |code| notes.add(&format!("exit {code}")))),
        }
    }

    /// As `options`, and one step has this fault.
    fn options_with(&self, name: &str, fault: Fault) -> ShutdownOptions {
        let mut options = self.options();
        match name {
            "server" => options.server = self.bad_step("server", fault),
            "worker" => options.workers = vec![self.bad_step("worker", fault)],
            "pool" => options.pools = vec![self.bad_step("pool", fault)],
            _ => options.telemetry = Some(self.bad_step("telemetry", fault)),
        }
        options
    }
}

// all workers are asked before the first one has ended: one that waits for its turn would take new
// events
#[test]
fn createshutdown_stops_the_server_then_the_consumers_then_the_pool_and_exits_0() {
    let lines = run("info", async {
        let notes = Notes::default();
        Shutdown::new(notes.options()).run("SIGTERM", 0).await;
        let expected = [
            "server",
            "server ended",
            "worker",
            "worker",
            "worker",
            "worker ended",
            "worker ended",
            "worker ended",
            "pool",
            "pool ended",
            "telemetry",
            "telemetry ended",
            "exit 0",
        ];
        assert_eq!(notes.all(), expected);
    });
    let first = lines.first().map(Value::to_string).unwrap_or_default();
    assert!(first.contains("SIGTERM"), "the first line: {first}");
}

#[test]
fn createshutdown_works_without_consumers() {
    run("silent", async {
        let notes = Notes::default();
        let options = ShutdownOptions {
            workers: Vec::new(),
            telemetry: None,
            ..notes.options()
        };
        Shutdown::new(options).run("SIGINT", 0).await;
        let expected = ["server", "server ended", "pool", "pool ended", "exit 0"];
        assert_eq!(notes.all(), expected);
    });
}

// The steps between are left out. The telemetry runs after the line, so that the collector gets it.
// A panic is a failure too, and its text can hold anything
#[test]
fn createshutdown_exits_1_and_logs_when() {
    let mut faults = Vec::new();
    for fault in [Fault::Fails, Fault::Panics] {
        for (bad, steps_before) in [
            ("server", &[][..]),
            ("worker", &["server"]),
            ("pool", &["server", "worker", "worker", "worker"]),
            (
                "telemetry",
                &["server", "worker", "worker", "worker", "pool"],
            ),
        ] {
            let name = format!("{bad} {fault:?}");
            let notes = Notes::default();
            let options = notes.options_with(bad, fault);
            let lines = run("info", stop(Shutdown::new(options)));

            let mut expected = Vec::from(steps_before);
            expected.push(bad);
            if bad != "telemetry" {
                expected.push("telemetry");
            }
            expected.push("exit 1");
            let mut begun = notes.all();
            begun.retain(|note| !note.ends_with(" ended"));
            if begun != expected {
                faults.push(format!("{name}: {begun:?}"));
            }

            let place = |key: &str, text: &str| lines.iter().position(|line| line[key] == text);
            let failed = lines.iter().filter(|l| l["msg"] == "shutdown failed");
            let failed: Vec<&Value> = failed.collect();
            let names_its_step = failed.iter().all(|line| line["step"] == bad);
            // The line of a panic stands beside it and says where.
            let errors = lines.iter().filter(|line| line["level"] == 50).count();
            let is_logged = match fault {
                Fault::Fails => errors == 1 && format!("{failed:?}").contains(" is broken"),
                Fault::Panics => errors == 2 && !format!("{lines:?}").contains(SECRET),
            };
            let next = if bad == "telemetry" {
                "exit 1"
            } else {
                "telemetry"
            };
            let is_in_time = place("msg", "shutdown failed") < place("note", next);
            if failed.len() != 1 || !names_its_step || !is_logged || !is_in_time {
                faults.push(format!("{name}: the log is {lines:?}"));
            }
        }
    }
    assert!(faults.is_empty(), "\n{}", faults.join("\n"));
}

// what goes wrong afterwards changes nothing any more
#[test]
fn telemetry_that_fails_after_another_step_is_not_a_second_failure() {
    let notes = Notes::default();
    let options = ShutdownOptions {
        telemetry: Some(notes.bad_step("telemetry", Fault::Fails)),
        ..notes.options_with("server", Fault::Fails)
    };
    let lines = run("info", stop(Shutdown::new(options)));
    assert_eq!(notes.all(), ["server", "telemetry", "exit 1"]);
    let failed = lines.iter().filter(|line| line["msg"] == "shutdown failed");
    assert_eq!(failed.count(), 1, "{lines:#?}");
}

// the slow one may be in the middle of an event, and its good end does not hide the failure
#[test]
fn worker_that_fails_does_not_end_the_wait_for_the_others() {
    let notes = Notes::default();
    let options = ShutdownOptions {
        workers: vec![
            notes.bad_step("bad worker", Fault::Fails),
            notes.step("slow worker", Duration::from_secs(1)),
        ],
        ..notes.options()
    };
    let lines = run("info", async {
        tokio::time::pause();
        stop(Shutdown::new(options)).await;
    });
    let expected = [
        "server",
        "server ended",
        "bad worker",
        "slow worker",
        "slow worker ended",
        "telemetry",
        "telemetry ended",
        "exit 1",
    ];
    assert_eq!(notes.all(), expected);
    let failed = lines.iter().filter(|line| line["msg"] == "shutdown failed");
    assert_eq!(failed.count(), 1, "{lines:#?}");
}

/// Takes the shutdown, so that it can run in a task of its own.
async fn stop(shutdown: Shutdown) {
    shutdown.run("SIGTERM", 0).await;
}

// the server can stop itself, for example when the bus is gone for good
#[test]
fn run_exits_with_the_code_of_its_caller() {
    let lines = run("info", async {
        let notes = Notes::default();
        let shutdown = Shutdown::new(notes.options());
        shutdown.run("the bus is gone", 1).await;
        // Also after the end: the steps have run, and the first code counts.
        shutdown.run("SIGTERM", 0).await;
        assert_eq!(notes.all().len(), 13, "{:?}", notes.all());
        assert_eq!(notes.all().last().map(String::as_str), Some("exit 1"));
    });
    let first = lines.first().map(Value::to_string).unwrap_or_default();
    assert!(first.contains("the bus is gone"), "the first line: {first}");
    // All steps did well: this is no failure of the shutdown.
    assert!(lines.iter().all(|line| line["level"] == 30), "{lines:#?}");
}

/// Runs the shutdown on the paused clock. The steps in `slow` take this long, the others nothing.
/// Gives how long it took, and its warn lines.
fn stop_slowly(notes: &Notes, slow: &[(&str, Duration)]) -> (Duration, Vec<String>) {
    let takes = |name: &str| {
        let slow = slow.iter().find(|(step, _)| *step == name);
        slow.map_or(Duration::ZERO, |(_, takes)| *takes)
    };
    let mut took = Duration::ZERO;
    let limit = Duration::from_secs(600);
    let lines = run_within(limit, "info", async {
        tokio::time::pause();
        let running = RunningRequests::new();
        let (work, needs) = (notes.clone(), takes("requests"));
        let route = post(async move || {
            work.step("requests", needs).await?;
            Ok::<_, AppError>(())
        });
        let options = ServiceOptions::new(|| async { true }).running_requests(running.clone());
        let app = create_service(options, Router::new().route("/orders", route));
        tokio::spawn(async move { send(&app, bare("POST", "/orders")).await });
        sleep(Duration::from_millis(1)).await;

        let step = |name| notes.step(name, takes(name));
        let options = ShutdownOptions {
            server: step("server"),
            running_requests: running,
            workers: vec![step("worker"), notes.step("worker", Duration::ZERO)],
            pools: vec![step("pool"), step("pool")],
            telemetry: Some(step("telemetry")),
            ..notes.options()
        };
        let started = Instant::now();
        Shutdown::new(options).run("SIGTERM", 0).await;
        took = started.elapsed();
    });
    let warnings = lines.iter().filter(|line| line["level"] == 40);
    (took, warnings.map(Value::to_string).collect())
}

// a hanging step costs its limit and not the whole stop: the later ones run, and the code stays
#[test]
fn step_over_its_limit_is_one_warning_and_no_failure() {
    let mut faults = Vec::new();
    for (name, seconds) in STEPS.into_iter().zip([5, 10, 60, 5, 5]) {
        let limit = Duration::from_secs(seconds);
        for (side, takes) in [
            ("under", limit - Duration::from_millis(100)),
            ("over", Duration::from_secs(300)),
        ] {
            let notes = Notes::default();
            let (took, warnings) = stop_slowly(&notes, &[(name, takes)]);
            // The request began 1 ms before, and a few tasks wait for each other.
            let (expected, few) = (takes.min(limit), Duration::from_millis(50));
            if took + few < expected || took > expected + few {
                faults.push(format!("{name} {side}: it took {took:?}"));
            }
            // Two pools hang, and each may have its own line.
            let is_warned = match side {
                "under" => warnings.is_empty(),
                _ if name == "pool" => matches!(warnings.len(), 1 | 2),
                _ => warnings.len() == 1,
            };
            if !is_warned || warnings.iter().any(|line| !line.contains(name)) {
                faults.push(format!("{name} {side}: the warnings are {warnings:?}"));
            }
            let all = notes.all();
            let missing = STEPS
                .iter()
                .find(|step| !all.iter().any(|note| note == *step));
            if missing.is_some() || all.last().is_none_or(|last| last != "exit 0") {
                faults.push(format!("{name} {side}: no {missing:?} in {all:?}"));
            }
        }
    }
    assert!(faults.is_empty(), "\n{}", faults.join("\n"));
}

// left alone it would go on beside the later steps
#[test]
fn step_over_its_limit_is_ended_where_it_waits() {
    let notes = Notes::default();
    let ticking = notes.clone();
    let worker: Step = Box::pin(async move {
        for _ in 0..1000 {
            ticking.add("tick");
            sleep(Duration::from_secs(1)).await;
        }
        Ok(())
    });
    let options = ShutdownOptions {
        workers: vec![worker],
        ..notes.options()
    };
    let ticks = || notes.all().iter().filter(|note| *note == "tick").count();
    run_within(Duration::from_secs(600), "silent", async {
        tokio::time::pause();
        stop(Shutdown::new(options)).await;
        let at_its_limit = ticks();
        assert!(at_its_limit >= 60, "it ended too early: {at_its_limit}");
        sleep(Duration::from_secs(100)).await;
        assert_eq!(ticks(), at_its_limit, "100 s later");
    });
}

// the container must get 90 s to stop, so all limits together stay below that
#[test]
fn shutdown_ends_after_85_s_when_every_step_hangs() {
    let notes = Notes::default();
    let hangs = STEPS.map(|name| (name, Duration::from_secs(300)));
    let (took, _) = stop_slowly(&notes, &hangs);
    assert_eq!(took.as_secs(), 85, "{took:?}: {:?}", notes.all());
    assert_eq!(notes.all().last().map(String::as_str), Some("exit 0"));
}

// axum waits for the other half without end, so a stranger could hold the stop
#[test]
fn half_a_request_does_not_hold_the_stop_of_a_real_server() {
    let notes = Notes::default();
    let lines = run_within(Duration::from_secs(600), "info", async {
        let (address, server) = real_server(Router::new(), RunningRequests::new()).await;
        let mut stranger = TcpStream::connect(address).await.expect("it listens");
        let half = b"GET /healthz HTTP/1.1\r\nHost: b";
        stranger.write_all(half).await.expect("it reads");
        // The server takes the connections in their order, so it has the one of the stranger too.
        let whole = b"GET /healthz HTTP/1.1\r\nHost: bar\r\nConnection: close\r\n\r\n";
        let answer = ask(address, whole).await;
        assert!(answer.starts_with("HTTP/1.1 200 "), "{answer}");

        tokio::time::pause();
        let started = Instant::now();
        let options = ShutdownOptions {
            server,
            ..notes.options()
        };
        Shutdown::new(options).run("SIGTERM", 0).await;
        let took = started.elapsed();
        assert!(took.as_secs() == 5, "it took {took:?}: {:?}", notes.all());
        // Held until here: a stranger that hangs up would end the wait.
        drop(stranger);
    });
    assert_eq!(notes.all().last().map(String::as_str), Some("exit 0"));
    let warnings = lines.iter().filter(|line| line["level"] == 40);
    let warnings: Vec<String> = warnings.map(Value::to_string).collect();
    assert!(
        matches!(&warnings[..], [line] if line.contains("server")),
        "{warnings:?}"
    );
}

/// A server with this router and this counter, and the step that stops it.
async fn real_server(app: Router, running: RunningRequests) -> (SocketAddr, Step) {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("a free port");
    let address = listener.local_addr().expect("an address");
    let (stop, stopped) = oneshot::channel::<()>();
    let options = ServiceOptions::new(|| async { true }).running_requests(running);
    let app = create_service(options, app);
    let server = axum::serve(
        listener,
        app.into_make_service_with_connect_info::<SocketAddr>(),
    );
    let server = server.with_graceful_shutdown(async {
        let _ = stopped.await;
    });
    let server = tokio::spawn(server.into_future());
    let step = Box::pin(async move {
        let _ = stop.send(());
        let ended = server.await.expect("the server does not panic");
        ended.map_err(|error| AppError::internal(error.into()))
    });
    (address, step)
}

/// Work that waits in the middle until the test lets it go on.
#[derive(Clone)]
struct HeldWork {
    notes: Notes,
    name: &'static str,
    began: Arc<Notify>,
    may_end: Arc<Notify>,
}

impl HeldWork {
    fn new(notes: &Notes, name: &'static str) -> Self {
        Self {
            notes: notes.clone(),
            name,
            began: Arc::default(),
            may_end: Arc::default(),
        }
    }

    async fn run(&self) {
        self.notes.add(self.name);
        self.began.notify_one();
        self.may_end.notified().await;
        self.notes.add(&format!("{} ended", self.name));
    }
}

/// Connects and sends these bytes.
async fn call(address: SocketAddr, bytes: &str) -> TcpStream {
    let mut caller = TcpStream::connect(address).await.expect("it listens");
    let sent = caller.write_all(bytes.as_bytes()).await;
    sent.expect("the server reads");
    caller
}

/// Sends the rest of a request. Gives the status of the answer and its error code.
async fn finish(mut caller: TcpStream, rest: &str) -> String {
    let sent = caller.write_all(rest.as_bytes()).await;
    sent.expect("the server reads");
    let mut answer = String::new();
    let read = caller.read_to_string(&mut answer).await;
    read.expect("the server answers");
    let (head, body) = answer.split_once("\r\n\r\n").expect("a whole answer");
    let status = head.split(' ').nth(1).expect("a status");
    let body: Value = serde_json::from_str(body).unwrap_or_default();
    let code = body["error"]["code"].as_str().unwrap_or("without an error");
    format!("{status} {code}")
}

/// The notes, and between them the steps that the shutdown itself has logged: those over their limit
/// and those that failed.
fn notes_and_logged_steps(lines: &[Value]) -> Vec<&str> {
    let texts = lines
        .iter()
        .map(|line| line["note"].as_str().or(line["step"].as_str()));
    texts.flatten().collect()
}

// Two callers have sent one half before the signal. The rest comes when the step `server` has given
// up: from the first one while another request is waited for, from the second one while the workers
// stop. Nothing waits for a route that begins now, so the exit could cut it
#[test]
fn request_that_is_whole_only_after_the_server_has_given_up_does_not_begin() {
    let json = "POST /late HTTP/1.1\r\nHost: bar\r\nConnection: close\r\n\
                Content-Type: application/json\r\nContent-Length: 2\r\n\r\n{";
    let mut faults = Vec::new();
    for (name, half, rest) in [
        (
            "half a header",
            "POST /late HTTP/1.1\r\nHost: b",
            "ar\r\nConnection: close\r\n\r\n",
        ),
        ("half a JSON body", json, "}"),
    ] {
        let lines = run("info", async {
            let notes = Notes::default();
            let request = HeldWork::new(&notes, "held request");
            let worker = HeldWork::new(&notes, "worker");
            let (held, late) = (request.clone(), notes.clone());
            let routes = Router::new()
                .route("/held", post(async move || held.run().await))
                .route("/late", post(async move || late.add("LATE ROUTE")));
            let running = RunningRequests::new();
            let (address, server) = real_server(routes, running.clone()).await;
            let during_the_wait = call(address, half).await;
            let during_the_workers = call(address, half).await;
            // The server takes the connections in their order, so it has the two halves too.
            let _held = call(address, "POST /held HTTP/1.1\r\nHost: bar\r\n\r\n").await;
            request.began.notified().await;

            let held = worker.clone();
            let options = ShutdownOptions {
                server,
                running_requests: running,
                workers: vec![Box::pin(async move {
                    held.run().await;
                    Ok(())
                })],
                ..notes.options()
            };
            let late_callers = async {
                // The step `server` ends after 5 s, and the next one has 10 s.
                sleep(Duration::from_secs(6)).await;
                // On the paused clock a limit could pass while an answer is on its way.
                tokio::time::resume();
                notes.add(&finish(during_the_wait, rest).await);
                request.may_end.notify_one();
                worker.began.notified().await;
                notes.add(&finish(during_the_workers, rest).await);
                worker.may_end.notify_one();
            };
            tokio::time::pause();
            tokio::join!(stop(Shutdown::new(options)), late_callers);
        });
        let expected = [
            "held request",
            "server", // is over its limit
            "503 unavailable",
            "held request ended",
            "worker",
            "503 unavailable",
            "worker ended",
            "pool",
            "pool ended",
            "telemetry",
            "telemetry ended",
            "exit 0",
        ];
        let happened = notes_and_logged_steps(&lines);
        if happened != expected {
            faults.push(format!("{name}: {happened:?}"));
        }
    }
    assert!(faults.is_empty(), "\n{}", faults.join("\n"));
}

// the other side of the rule: this one began before the signal
#[test]
fn request_in_work_is_waited_for_and_gets_its_answer_after_the_server_has_given_up() {
    let lines = run("info", async {
        let notes = Notes::default();
        let (started, work) = (Arc::new(Notify::new()), notes.clone());
        let begins = started.clone();
        let route = post(async move || {
            begins.notify_one();
            // Longer than the 5 s of the step `server`, shorter than the 10 s that come after them.
            work.step("request", Duration::from_secs(7)).await
        });
        let running = RunningRequests::new();
        let routes = Router::new().route("/orders", route);
        let (address, server) = real_server(routes, running.clone()).await;
        let whole = "POST /orders HTTP/1.1\r\nHost: bar\r\nConnection: close\r\n\r\n";
        let caller = call(address, whole).await;
        started.notified().await;

        tokio::time::pause();
        let options = ShutdownOptions {
            server,
            running_requests: running,
            workers: vec![notes.step("worker", A_MOMENT)],
            ..notes.options()
        };
        stop(Shutdown::new(options)).await;
        tokio::time::resume();
        assert_eq!(finish(caller, "").await, "200 without an error");
    });
    let expected = [
        "request",
        "server", // is over its limit
        "request ended",
        "worker",
        "worker ended",
        "pool",
        "pool ended",
        "telemetry",
        "telemetry ended",
        "exit 0",
    ];
    assert_eq!(notes_and_logged_steps(&lines), expected);
}

#[test]
fn createshutdown_ignores_a_second_signal_while_shutting_down() {
    run("silent", async {
        let notes = Notes::default();
        let shutdown = Shutdown::new(notes.options());
        tokio::join!(shutdown.run("SIGTERM", 0), shutdown.run("SIGINT", 0));
        // Also after the end: the steps have run.
        shutdown.run("SIGINT", 0).await;
        assert_eq!(notes.all().len(), 13, "{:?}", notes.all());
    });
}

// each of them starts it, and the other one is then ignored
#[test]
fn listenforshutdown_shuts_down_on_sigterm_and_on_sigint() {
    if run_as_second_process() {
        return;
    }
    for (first, second) in [("TERM", "INT"), ("INT", "TERM")] {
        let name = "listenforshutdown_shuts_down_on_sigterm_and_on_sigint";
        let mut server = SecondProcess::start(name, "listen");
        server.wait_for("it listens");
        server.signal(first);
        // The server step now waits for a line, so the second signal comes during the stop.
        server.wait_for("server");
        server.signal(second);
        let (code, lines) = server.release();
        assert_eq!(code, Some(0), "{first}, then {second}: {lines:?}");
        let expected = ["it listens", "server", "pool", "telemetry"];
        assert_eq!(lines, expected, "{first}, then {second}");
    }
}

// The code of the process is that of the shutdown. The second process writes its steps to stderr and
// nothing else gets there, so the text of a panic would be seen
#[test]
fn default_exit_calls_process_exit_when_no_exit_function_is_given() {
    if run_as_second_process() {
        return;
    }
    let name = "default_exit_calls_process_exit_when_no_exit_function_is_given";
    for (role, code, steps) in [
        ("good", 0, &["server", "pool", "telemetry"][..]),
        ("bad", 1, &["server", "telemetry"]),
        ("panics", 1, &["server", "telemetry"]),
        // The server listens for signals and stops by itself.
        ("itself", 1, &["it listens", "server", "pool", "telemetry"]),
    ] {
        let (ended_with, lines) = SecondProcess::start(name, role).release();
        assert_eq!(lines, steps, "{role}");
        assert_eq!(ended_with, Some(code), "{role}");
    }
}

// the work of a caller that has left comes between the server and the workers
#[test]
fn requests_without_a_caller_end_before_the_workers_stop() {
    run("silent", async {
        let notes = Notes::default();
        let running = RunningRequests::new();
        let started = Arc::new(Notify::new());
        let (work, begins) = (notes.clone(), started.clone());
        let routes = Router::new().route(
            "/orders",
            post(async move || {
                begins.notify_one();
                sleep(Duration::from_millis(200)).await;
                work.add("the request ended");
            }),
        );
        let options = ServiceOptions::new(|| async { true }).running_requests(running.clone());
        let app = create_service(options, routes);
        let caller = tokio::spawn(async move { send(&app, bare("POST", "/orders")).await });
        started.notified().await;
        caller.abort();

        let options = ShutdownOptions {
            running_requests: running,
            ..notes.options()
        };
        Shutdown::new(options).run("SIGTERM", 0).await;
        let notes = notes.all();
        let expected = ["server", "server ended", "the request ended", "worker"];
        assert_eq!(notes.get(..4).unwrap_or(&notes), expected);
        assert_eq!(notes.last().map(String::as_str), Some("exit 0"));
    });
}

// with a real server, a real pool and a caller that hangs up
#[test]
fn work_of_a_caller_that_has_left_is_saved_before_the_pool_closes() {
    run("silent", async {
        let db = database(file!(), "a caller that has left").await;
        let pool = create_pool(&db.config(2));
        let create = "CREATE TABLE saved (message_id CHAR(36) NOT NULL)";
        common::run(&pool, create).await;

        let running = RunningRequests::new();
        let started = Arc::new(Notify::new());
        let (work, begins) = (pool.clone(), started.clone());
        let routes = Router::new().route(
            "/orders",
            post(async move || {
                begins.notify_one();
                sleep(Duration::from_millis(300)).await;
                let insert = "INSERT INTO saved (message_id) VALUES ('order-1')";
                sqlx::query(insert).execute(&work).await?;
                Ok::<_, AppError>(())
            }),
        );
        let options = ServiceOptions::new(|| async { true }).running_requests(running.clone());
        let app = create_service(options, routes);
        let app = app.into_make_service_with_connect_info::<SocketAddr>();
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("a free port");
        let address = listener.local_addr().expect("an address");
        let (stop, stopped) = oneshot::channel::<()>();
        let server = axum::serve(listener, app).with_graceful_shutdown(async {
            let _ = stopped.await;
        });
        let server = tokio::spawn(server.into_future());

        let mut caller = TcpStream::connect(address).await.expect("it listens");
        let request = b"POST /orders HTTP/1.1\r\nHost: bar\r\nContent-Length: 0\r\n\r\n";
        caller.write_all(request).await.expect("it reads");
        started.notified().await;
        drop(caller);

        let notes = Notes::default();
        let closing = pool.clone();
        let options = ShutdownOptions {
            server: Box::pin(async move {
                let _ = stop.send(());
                let ended = server.await.expect("the server does not panic");
                ended.map_err(|error| AppError::internal(error.into()))
            }),
            running_requests: running,
            pools: vec![Box::pin(async move {
                closing.close().await;
                Ok(())
            })],
            ..notes.options()
        };
        Shutdown::new(options).run("SIGTERM", 0).await;
        assert!(pool.is_closed(), "the pool is open: {:?}", notes.all());
        assert_eq!(texts(&db.pool(1), SAVED).await, ["order-1"]);
    });
}

// the worker of a real queue ends its event before the pools close
#[test]
fn event_in_work_is_finished_before_the_pools_close() {
    run("silent", async {
        let stage = consumer_stage(file!(), "shutdown").await;
        add(&stage, &[1]).await;
        let queue = queue(&stage, Mode::One);
        let (pool, bus) = (queue.pool.clone(), queue.bus.clone());
        let (calls, permits) = (Calls::default(), Arc::new(Semaphore::new(0)));
        let consumer = consume(queue, held_subscriber(&calls, &permits));
        calls.wait_for(1).await;

        let notes = Notes::default();
        let closing = [pool.clone(), bus.clone()];
        let options = ShutdownOptions {
            workers: vec![Box::pin(async move {
                consumer.stop().await;
                Ok(())
            })],
            pools: closing
                .into_iter()
                .map(|pool| -> Step {
                    Box::pin(async move {
                        pool.close().await;
                        Ok(())
                    })
                })
                .collect(),
            ..notes.options()
        };
        let stopping = tokio::spawn(stop(Shutdown::new(options)));
        sleep(Duration::from_millis(200)).await;
        assert_eq!(notes.all(), ["server", "server ended"], "the event is held");
        assert!(!pool.is_closed() && !bus.is_closed(), "the event is held");

        permits.add_permits(1);
        stopping.await.expect("the shutdown does not panic");
        assert!(pool.is_closed() && bus.is_closed(), "the pools are open");
        assert_eq!(texts(&stage.pool, SAVED).await, [id(1)]);
        let waiting = texts(&stage.bus, consumer_tools::WAITING).await;
        assert!(waiting.is_empty(), "it would come again: {waiting:?}");
        assert_eq!(notes.all().last().map(String::as_str), Some("exit 0"));
    });
}

/// What a test does in its second process: it listens for signals or runs the shutdown, with the
/// real exit. It writes its steps to stderr. False in the first process.
fn run_as_second_process() -> bool {
    let Ok(role) = std::env::var(ROLE) else {
        return false;
    };
    let step = |name: &'static str| -> Step {
        let is_bad = role == "bad" && name == "server";
        let panics = role == "panics" && name == "server";
        let waits = role == "listen" && name == "server";
        Box::pin(async move {
            eprintln!("{name}");
            if waits {
                let read = || std::io::stdin().read_line(&mut String::new());
                let _ = tokio::task::spawn_blocking(read).await;
            }
            assert!(!panics, "{SECRET}");
            match is_bad {
                true => Err(AppError::internal("it is broken".into())),
                false => Ok(()),
            }
        })
    };
    let shutdown = Arc::new(Shutdown::new(ShutdownOptions {
        server: step("server"),
        running_requests: RunningRequests::new(),
        workers: Vec::new(),
        pools: vec![step("pool")],
        telemetry: Some(step("telemetry")),
        exit: None,
    }));
    run("silent", async {
        if role == "listen" || role == "itself" {
            listen_for_shutdown(shutdown.clone()).expect("the system lets it listen");
            eprintln!("it listens");
        }
        match &*role {
            "listen" => sleep(WAIT).await,
            "itself" => shutdown.run("the bus is gone", 1).await,
            _ => shutdown.run("SIGTERM", 0).await,
        }
        eprintln!("the process goes on");
    });
    true
}

/// This test program again, with one test. It ends with this value.
struct SecondProcess {
    child: Child,
    lines: mpsc::Receiver<String>,
    seen: Vec<String>,
}

impl SecondProcess {
    fn start(test: &str, role: &str) -> Self {
        let program = std::env::current_exe().expect("the test has a file");
        // Started without a shell: a job that a shell starts with `&` ignores SIGINT.
        let mut child = Command::new(program)
            .args(["--exact", test, "--nocapture"])
            .env(ROLE, role)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .expect("the second process starts");
        let stderr = child.stderr.take().expect("its stderr is a pipe");
        let (sender, lines) = mpsc::channel();
        std::thread::spawn(move || {
            for line in BufReader::new(stderr).lines().map_while(Result::ok) {
                let _ = sender.send(line);
            }
        });
        Self {
            child,
            lines,
            seen: Vec::new(),
        }
    }

    #[track_caller]
    fn wait_for(&mut self, text: &str) {
        while self.seen.last().is_none_or(|line| line != text) {
            match self.lines.recv_timeout(WAIT) {
                Ok(line) => self.seen.push(line),
                Err(error) => panic!("no line {text:?}, {error}: {:#?}", self.seen),
            }
        }
    }

    /// With the `kill` that is a part of the shell: the image of the CI has no such program.
    fn signal(&self, signal: &str) {
        let command = format!("kill -s {signal} {}", self.child.id());
        let status = Command::new("sh").args(["-c", &command]).status();
        assert!(status.expect("sh runs").success(), "{command}");
    }

    /// Lets the server step go on. Gives the exit code and all lines.
    fn release(mut self) -> (Option<i32>, Vec<String>) {
        let mut stdin = self.child.stdin.take().expect("its stdin is a pipe");
        // It may have ended already.
        let _ = stdin.write_all(b"\n");
        while let Ok(line) = self.lines.recv_timeout(WAIT) {
            self.seen.push(line);
        }
        // Its stderr is closed, or it hangs.
        let _ = self.child.kill();
        let status = self.child.wait().expect("the second process ends");
        (status.code(), std::mem::take(&mut self.seen))
    }
}

impl Drop for SecondProcess {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
