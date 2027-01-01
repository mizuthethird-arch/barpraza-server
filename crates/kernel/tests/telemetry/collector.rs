//! A small collector over HTTP.

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::thread;

use crate::memory::lock;

/// The path and the body of each request.
type Requests = Arc<Mutex<Vec<(String, Vec<u8>)>>>;

/// Keeps what it gets. Its threads end with the process.
pub struct Collector {
    pub endpoint: String,
    requests: Requests,
}

impl Collector {
    pub fn start() -> Self {
        Self::new(true)
    }

    /// It takes every request and never answers.
    pub fn silent() -> Self {
        Self::new(false)
    }

    fn new(answers: bool) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").expect("a port is free");
        let address = listener.local_addr().expect("it has an address");
        let requests = Requests::default();
        let kept = requests.clone();
        thread::spawn(move || {
            for caller in listener.incoming().flatten() {
                let kept = kept.clone();
                thread::spawn(move || serve(caller, answers, &kept));
            }
        });
        Self {
            endpoint: format!("http://{address}"),
            requests,
        }
    }

    pub fn env(&self) -> HashMap<String, String> {
        env(&self.endpoint)
    }

    /// The bodies for this path, as text with the bytes of protobuf in between.
    pub fn got(&self, path: &str) -> String {
        let requests = lock(&self.requests);
        let bodies = requests.iter().filter(|(p, _)| p == path);
        bodies
            .map(|(_, body)| String::from_utf8_lossy(body).into_owned())
            .collect()
    }

    pub fn paths(&self) -> Vec<String> {
        let mut paths: Vec<String> = lock(&self.requests)
            .iter()
            .map(|(path, _)| path.clone())
            .collect();
        paths.sort();
        paths.dedup();
        paths
    }
}

/// The settings with this endpoint.
pub fn env(endpoint: &str) -> HashMap<String, String> {
    HashMap::from([(
        "OTEL_EXPORTER_OTLP_ENDPOINT".to_string(),
        endpoint.to_string(),
    )])
}

/// An endpoint at which nobody listens.
pub fn refusing() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").expect("a port is free");
    let address = listener.local_addr().expect("it has an address");
    format!("http://{address}")
}

/// Reads requests from one connection until it closes.
fn serve(caller: TcpStream, answers: bool, kept: &Requests) -> Option<()> {
    let mut reader = BufReader::new(caller);
    loop {
        let mut start = String::new();
        reader.read_line(&mut start).ok().filter(|read| *read > 0)?;
        let path = start.split(' ').nth(1)?.to_string();
        let mut length = 0;
        loop {
            let mut header = String::new();
            reader.read_line(&mut header).ok()?;
            let header = header.trim().to_ascii_lowercase();
            if header.is_empty() {
                break;
            }
            if let Some(value) = header.strip_prefix("content-length:") {
                length = value.trim().parse().ok()?;
            }
        }
        let mut body = vec![0; length];
        reader.read_exact(&mut body).ok()?;
        lock(kept).push((path, body));
        if answers {
            let answer = b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\n\r\n";
            reader.get_mut().write_all(answer).ok()?;
        }
    }
}
