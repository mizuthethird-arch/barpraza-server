//! An outage of MySQL for one test only.

use std::io;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Duration;

use kernel::config::BaseConfig;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::watch;
use tokio::task::{JoinHandle, JoinSet};
use tokio::time::{sleep, timeout};

use crate::common::TestDb;

/// Forwards a port to MySQL, so an outage needs no restart of the server.
pub struct Proxy {
    port: u16,
    is_up: watch::Sender<bool>,
    cuts: Arc<AtomicBool>,
    mutes: Arc<AtomicBool>,
    refused: Arc<AtomicUsize>,
    serves: JoinHandle<()>,
}

impl Proxy {
    pub async fn start(db: &TestDb) -> Self {
        let config = db.config(1);
        let listener = TcpListener::bind("127.0.0.1:0")
            .await
            .expect("a port is free");
        let port = listener.local_addr().expect("it has a port").port();
        let (is_up, changes) = watch::channel(true);
        let refused = Arc::<AtomicUsize>::default();
        let cuts = Arc::<AtomicBool>::default();
        let mutes = Arc::<AtomicBool>::default();
        let server = (config.db_host, config.db_port);
        let serves = tokio::spawn(serve(
            listener,
            server,
            changes,
            refused.clone(),
            cuts.clone(),
            mutes.clone(),
        ));
        Self {
            port,
            is_up,
            cuts,
            mutes,
            refused,
            serves,
        }
    }

    /// The settings of a database behind this port.
    pub fn config(&self, db: &TestDb) -> BaseConfig {
        BaseConfig {
            db_host: "127.0.0.1".to_string(),
            db_port: self.port,
            ..db.config(4)
        }
    }

    /// Ends every connection, and each new one at once. It still listens: nobody else gets the
    /// port, and the pool does not try for 5 seconds.
    pub fn down(&self) {
        self.refused.store(0, Ordering::SeqCst);
        self.is_up.send_replace(false);
    }

    pub fn up(&self) {
        self.is_up.send_replace(true);
    }

    /// Ends the next connection that sends something, and MySQL does not get it.
    pub fn cut_at_the_next_statement(&self) {
        self.cuts.store(true, Ordering::SeqCst);
    }

    /// MySQL gets the next statement of a connection, and the client gets no answer any more.
    #[allow(dead_code)] // Only one of the programs needs it.
    pub fn mute_from_the_next_statement(&self) {
        self.mutes.store(true, Ordering::SeqCst);
    }

    /// Waits until this many connections were refused since `down()`.
    pub async fn wait_for_refused(&self, number: usize) {
        let refused = async {
            while self.refused.load(Ordering::SeqCst) < number {
                sleep(Duration::from_millis(10)).await;
            }
        };
        let result = timeout(Duration::from_secs(10), refused).await;
        result.expect("the worker tries again");
    }
}

impl Drop for Proxy {
    fn drop(&mut self) {
        self.serves.abort();
    }
}

async fn serve(
    listener: TcpListener,
    server: (String, u16),
    mut is_up: watch::Receiver<bool>,
    refused: Arc<AtomicUsize>,
    cuts: Arc<AtomicBool>,
    mutes: Arc<AtomicBool>,
) {
    let mut connections = JoinSet::new();
    loop {
        tokio::select! {
            _ = is_up.changed() => {
                if !*is_up.borrow() {
                    connections.shutdown().await;
                }
            }
            client = listener.accept() => {
                let (client, _) = client.expect("a client connects");
                if *is_up.borrow() {
                    connections.spawn(forward(client, server.clone(), cuts.clone(), mutes.clone()));
                } else {
                    refused.fetch_add(1, Ordering::SeqCst);
                }
            }
        }
    }
}

async fn forward(
    mut client: TcpStream,
    server: (String, u16),
    cuts: Arc<AtomicBool>,
    mutes: Arc<AtomicBool>,
) -> io::Result<()> {
    let mut server = TcpStream::connect(server).await?;
    let (mut question, mut answer) = ([0; 4096], [0; 4096]);
    let mut is_mute = false;
    loop {
        tokio::select! {
            read = client.read(&mut question) => {
                let length = read?;
                if length == 0 || cuts.swap(false, Ordering::SeqCst) {
                    return Ok(());
                }
                is_mute |= mutes.swap(false, Ordering::SeqCst);
                server.write_all(&question[..length]).await?;
            }
            read = server.read(&mut answer) => {
                let length = read?;
                if length == 0 {
                    return Ok(());
                }
                if !is_mute {
                    client.write_all(&answer[..length]).await?;
                }
            }
        }
    }
}
