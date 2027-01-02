use std::ops::{Deref, DerefMut};
use std::pin::Pin;
use std::time::Duration;

use sqlx::mysql::{MySql, MySqlConnectOptions, MySqlConnection, MySqlPool, MySqlPoolOptions};
use sqlx::{ConnectOptions, Transaction, raw_sql};
use tokio::time::timeout;
use tracing::{Instrument, Span};

use crate::config::BaseConfig;
use crate::error::AppError;
use crate::workers::guarded;

/// How long a caller waits for a connection, a new one or one of the pool.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);

/// How long a connection that comes back has for its ROLLBACK.
const ROLLBACK_TIMEOUT: Duration = Duration::from_secs(1);

/// The connections of one module.
pub type DbPool = MySqlPool;

/// Work on the database, boxed so that it also runs in a spawned task and in a handler.
pub type DbFuture<'a, T> = Pin<Box<dyn Future<Output = Result<T, AppError>> + Send + 'a>>;

/// A running transaction. It is used like a connection: `&mut **transaction`.
pub struct Tx<'a> {
    transaction: Transaction<'a, MySql>,
    /// From `events::after_commit`.
    pub(crate) after_commit: Vec<Pin<Box<dyn Future<Output = ()> + Send>>>,
}

impl Deref for Tx<'_> {
    type Target = MySqlConnection;

    fn deref(&self) -> &MySqlConnection {
        &self.transaction
    }
}

impl DerefMut for Tx<'_> {
    fn deref_mut(&mut self) -> &mut MySqlConnection {
        &mut self.transaction
    }
}

/// The pool of a module. It opens no connection by itself.
pub fn create_pool(config: &BaseConfig) -> DbPool {
    // sqlx adds modes of its own. The session keeps those of the server.
    pool_with_session(config, "SET SESSION sql_mode = @@GLOBAL.sql_mode")
}

/// The pool of the schema `bus`. As `create_pool`, but each connection runs at READ COMMITTED: many
/// relays and workers write to the same table, and the gap locks of the default level could make
/// them wait for each other.
pub fn create_bus_pool(config: &BaseConfig) -> DbPool {
    pool_with_session(
        config,
        "SET SESSION sql_mode = @@GLOBAL.sql_mode,
         SESSION transaction_isolation = 'READ-COMMITTED'",
    )
}

/// `session` is the statement that prepares each new connection.
fn pool_with_session(config: &BaseConfig, session: &'static str) -> DbPool {
    let options = MySqlConnectOptions::new()
        .host(&config.db_host)
        .port(config.db_port)
        .username(&config.db_user)
        .password(&config.db_password)
        .database(&config.db_name)
        .collation("utf8mb4_unicode_ci")
        .timezone("+00:00".to_string())
        // A statement can hold values of a row: none goes into the log.
        .disable_statement_logging();

    MySqlPoolOptions::new()
        .max_connections(config.db_connection_limit)
        .acquire_timeout(CONNECT_TIMEOUT)
        .after_connect(move |connection, _| {
            Box::pin(async move {
                sqlx::query(session).execute(connection).await?;
                Ok(())
            })
        })
        .after_release(|connection, _| Box::pin(clean_up(connection)))
        .connect_lazy_with(options)
}

/// Ends a transaction that a caller left open. An error throws the connection away.
///
/// sqlx knows of a transaction only after the answer of BEGIN. A caller that is dropped before
/// leaves it open, and the next write of another caller would be lost.
async fn clean_up(connection: &mut MySqlConnection) -> Result<bool, sqlx::Error> {
    let rollback = raw_sql("ROLLBACK").execute(connection);
    match timeout(ROLLBACK_TIMEOUT, rollback).await {
        Ok(Ok(_)) => Ok(true),
        // sqlx logs this error. The one of MySQL can be the late answer to a statement of the
        // dropped caller, with values of a row.
        _ => Err(sqlx::Error::Protocol("the ROLLBACK failed".to_string())),
    }
}

/// True when the database answers.
pub async fn ping(pool: &DbPool) -> bool {
    sqlx::query("SELECT 1").execute(pool).await.is_ok()
}

/// Runs `work` in one transaction: all of it is kept, or nothing. The pool comes from `create_pool`,
/// which also cleans up after a caller that goes away.
/// The first error is the answer, also when the rollback fails too.
///
/// An error of COMMIT is an error too. `Unavailable` does not mean that nothing was saved: when the
/// connection is lost at COMMIT, nobody knows, and so it is when the caller goes away there.
/// A route that writes needs its idempotency key.
///
/// `work` passes on every error of the database, except a code that it expects, such as 1062.
/// After a deadlock (1213) MySQL has ended the transaction: what `work` writes then is saved at once.
///
/// `work` may borrow values that live for `'a`.
pub async fn with_transaction<'a, T>(
    pool: &DbPool,
    work: impl for<'c> FnOnce(&'c mut Tx<'a>) -> DbFuture<'c, T> + Send,
) -> Result<T, AppError> {
    let mut tx = Tx {
        transaction: pool.begin().await?,
        after_commit: Vec::new(),
    };
    match work(&mut tx).await {
        Ok(value) => {
            tx.transaction.commit().await?;
            for work in tx.after_commit {
                start_guarded(work);
            }
            Ok(value)
        }
        Err(error) => {
            // When it fails, `clean_up` rolls back again or throws the connection away.
            let _ = tx.transaction.rollback().await;
            Err(error)
        }
    }
}

/// Starts `work` in a task of its own, which nobody waits for. A panic in it is only logged.
fn start_guarded(work: impl Future<Output = ()> + Send + 'static) {
    let work = guarded(async move {
        work.await;
        Ok(())
    });
    tokio::spawn(work.instrument(Span::current()));
}
