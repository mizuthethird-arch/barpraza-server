//! The server stops in order. The first six tests are the cases of `shutdown.test.ts`.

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
use http_tools::{bare, run, send};
use kernel::db::create_pool;
use kernel::error::AppError;
use kernel::http::{RunningRequests, ServiceOptions, create_service};
use kernel::messaging::consumer::{Mode, consume};
use kernel::shutdown::{Shutdown, ShutdownOptions, Step, listen_for_shutdown};
use kernel::workers::lock;
use serde_json::Value;
use tokio::io::AsyncWriteExt;
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{Notify, Semaphore, oneshot};
use tokio::time::sleep;

/// Set in the second process of a test. It says what that one does.
const ROLE: &str = "SHUTDOWN_TEST_ROLE";
/// Longer than a child needs, shorter than a person waits.
const WAIT: Duration = Duration::from_secs(10);

/// What happened, in its order.
#[derive(Clone, Default)]
struct Notes(Arc<Mutex<Vec<String>>>);

impl Notes {
    fn add(&self, text: &str) {
        lock(&self.0).push(text.to_string());
    }

    fn all(&self) -> Vec<String> {
        lock(&self.0).clone()
    }

    /// A step that takes 20 ms, so that one that does not wait for it is seen. The one named `bad`
    /// fails.
    fn step(&self, name: &'static str, bad: &str) -> Step {
        let notes = self.clone();
        let is_bad = name == bad;
        Box::pin(async move {
            notes.add(name);
            sleep(Duration::from_millis(20)).await;
            if is_bad {
                return Err(AppError::internal(format!("{name} is broken").into()));
            }
            notes.add(&format!("{name} ended"));
            Ok(())
        })
    }

    /// A server with two workers and one pool, as in the original. The exit is a note and a line.
    fn options(&self, bad: &str) -> ShutdownOptions {
        let notes = self.clone();
        ShutdownOptions {
            server: self.step("server", bad),
            running_requests: RunningRequests::new(),
            workers: vec![self.step("worker-1", bad), self.step("worker-2", bad)],
            pools: vec![self.step("pool", bad)],
            telemetry: Some(self.step("telemetry", bad)),
            exit: Some(Box::new(move |code| {
                tracing::info!("the exit is called");
                notes.add(&format!("exit {code}"));
            })),
        }
    }
}

#[test]
fn createshutdown_stops_the_server_then_the_consumers_then_the_pool_and_exits_0() {
    let lines = run("info", async {
        let notes = Notes::default();
        Shutdown::new(notes.options("")).run("SIGTERM").await;
        let expected = [
            "server",
            "server ended",
            "worker-1",
            "worker-1 ended",
            "worker-2",
            "worker-2 ended",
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
            ..notes.options("")
        };
        Shutdown::new(options).run("SIGINT").await;
        let expected = ["server", "server ended", "pool", "pool ended", "exit 0"];
        assert_eq!(notes.all(), expected);
    });
}

// one line, before the exit, and no later step
#[test]
fn createshutdown_exits_1_and_logs_when() {
    let mut faults = Vec::new();
    for (bad, steps_before) in [
        ("server", 0),
        ("worker-1", 1),
        ("worker-2", 2),
        ("pool", 3),
        ("telemetry", 4),
    ] {
        let notes = Notes::default();
        let options = notes.options(bad);
        let lines = run("info", stop(Shutdown::new(options)));

        let names = ["server", "worker-1", "worker-2", "pool", "telemetry"];
        let mut expected: Vec<String> = names[..steps_before]
            .iter()
            .flat_map(|name| [name.to_string(), format!("{name} ended")])
            .collect();
        expected.extend([bad.to_string(), "exit 1".to_string()]);
        if notes.all() != expected {
            faults.push(format!("{bad}: {:?}", notes.all()));
        }

        let errors: Vec<usize> = (0..lines.len())
            .filter(|number| lines[*number]["level"] == 50)
            .collect();
        let exit = lines.iter().position(|l| l["msg"] == "the exit is called");
        let is_logged = matches!(errors[..], [line]
            if Some(line) < exit && lines[line].to_string().contains(&format!("{bad} is broken")));
        if !is_logged {
            faults.push(format!("{bad}: the log is {lines:?}"));
        }
    }
    assert!(faults.is_empty(), "\n{}", faults.join("\n"));
}

/// Takes the shutdown, so that it can run in a task of its own.
async fn stop(shutdown: Shutdown) {
    shutdown.run("SIGTERM").await;
}

#[test]
fn createshutdown_ignores_a_second_signal_while_shutting_down() {
    run("silent", async {
        let notes = Notes::default();
        let shutdown = Shutdown::new(notes.options(""));
        tokio::join!(shutdown.run("SIGTERM"), shutdown.run("SIGINT"));
        // Also after the end: the steps have run.
        shutdown.run("SIGINT").await;
        assert_eq!(notes.all().len(), 11, "{:?}", notes.all());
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
        let expected = ["it listens", "server", "pool"];
        assert_eq!(lines, expected, "{first}, then {second}");
    }
}

// the code of the process is that of the shutdown
#[test]
fn default_exit_calls_process_exit_when_no_exit_function_is_given() {
    if run_as_second_process() {
        return;
    }
    let name = "default_exit_calls_process_exit_when_no_exit_function_is_given";
    for (role, code, steps) in [
        ("good", 0, &["server", "pool"][..]),
        ("bad", 1, &["server"][..]),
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
            ..notes.options("")
        };
        Shutdown::new(options).run("SIGTERM").await;
        let notes = notes.all();
        let expected = ["server", "server ended", "the request ended", "worker-1"];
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
            ..notes.options("")
        };
        Shutdown::new(options).run("SIGTERM").await;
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
            ..notes.options("")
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
        let waits = role == "listen" && name == "server";
        Box::pin(async move {
            eprintln!("{name}");
            if waits {
                let read = || std::io::stdin().read_line(&mut String::new());
                let _ = tokio::task::spawn_blocking(read).await;
            }
            match is_bad {
                true => Err(AppError::internal("it is broken".into())),
                false => Ok(()),
            }
        })
    };
    let shutdown = Shutdown::new(ShutdownOptions {
        server: step("server"),
        running_requests: RunningRequests::new(),
        workers: Vec::new(),
        pools: vec![step("pool")],
        telemetry: None,
        exit: None,
    });
    run("silent", async {
        if role == "listen" {
            listen_for_shutdown(shutdown).expect("the system lets it listen");
            eprintln!("it listens");
            sleep(WAIT).await;
        } else {
            shutdown.run("SIGTERM").await;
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
