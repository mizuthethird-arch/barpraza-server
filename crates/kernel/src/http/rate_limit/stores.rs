//! Where the tries are counted: in this process, or in MySQL.

use std::collections::HashMap;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

use time::OffsetDateTime;
use tokio::time::Instant;

use crate::clock::Clock;
use crate::db::{DbFuture, DbPool, Tx, with_transaction};
use crate::error::AppError;
use crate::http::deadlock::retry;
use crate::workers::lock;

/// A counted try.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Hit {
    /// The tries in this window, with this one.
    pub count: u32,
    /// The time until the window ends.
    pub resets_in: Duration,
}

/// Counts the tries of each key in a fixed window, which starts with the first try.
pub trait LimitStore: Send + Sync {
    fn hit<'a>(&'a self, key: &'a str, window: Duration) -> DbFuture<'a, Hit>;

    /// Takes one try back. The count does not go under 0, and an unknown key is no error.
    ///
    /// An undo that comes after its window takes a try of the next one, if that has begun. That is
    /// accepted: it is one try, and only for a request that ran over the end of its window.
    fn undo<'a>(&'a self, key: &'a str) -> DbFuture<'a, ()>;
}

/// How often the store in memory looks for windows that have ended.
const SWEEP_EVERY: Duration = Duration::from_secs(60);

/// Counts in this process. A restart forgets everything.
#[derive(Default)]
pub struct MemoryStore {
    windows: Mutex<Windows>,
}

#[derive(Default)]
struct Windows {
    by_key: HashMap<String, Window>,
    /// None before the first hit.
    last_sweep: Option<Instant>,
}

struct Window {
    count: u32,
    ends_at: Instant,
}

impl MemoryStore {
    pub fn new() -> Self {
        Self::default()
    }

    /// The keys that it holds, also those of windows that have ended since the last sweep.
    pub fn keys(&self) -> Vec<String> {
        lock(&self.windows).by_key.keys().cloned().collect()
    }
}

impl LimitStore for MemoryStore {
    fn hit<'a>(&'a self, key: &'a str, window: Duration) -> DbFuture<'a, Hit> {
        Box::pin(async move { Ok(lock(&self.windows).hit(key, window)) })
    }

    fn undo<'a>(&'a self, key: &'a str) -> DbFuture<'a, ()> {
        Box::pin(async move {
            if let Some(window) = lock(&self.windows).by_key.get_mut(key) {
                window.count = window.count.saturating_sub(1);
            }
            Ok(())
        })
    }
}

impl Windows {
    fn hit(&mut self, key: &str, length: Duration) -> Hit {
        let now = Instant::now();
        self.sweep(now);

        let new = || Window {
            count: 0,
            ends_at: now + length,
        };
        let window = self.by_key.entry(key.to_string()).or_insert_with(new);
        if window.ends_at <= now {
            *window = new();
        }
        window.count = window.count.saturating_add(1);
        Hit {
            count: window.count,
            resets_in: window.ends_at - now,
        }
    }

    /// Stands inside of a hit, so the store needs no task of its own.
    fn sweep(&mut self, now: Instant) {
        let is_due = |last: Instant| now - last >= SWEEP_EVERY;
        if self.last_sweep.is_none_or(is_due) {
            self.by_key.retain(|_, window| window.ends_at > now);
            self.last_sweep = Some(now);
        }
    }
}

/// After this number of hits a store in MySQL deletes old rows.
const DELETE_EVERY: u32 = 100;

/// Counts in `rate_limits` of the schema `bus`, for all servers together. A restart forgets nothing.
///
/// A clock of the server that was ahead leaves windows that end late: a caller can be refused until
/// that time.
pub struct MySqlStore {
    pool: DbPool,
    clock: Clock,
    /// The hits that this store has counted.
    hits: AtomicU32,
}

impl MySqlStore {
    /// `bus_pool` comes from `create_bus_pool`.
    pub fn new(bus_pool: DbPool, clock: Clock) -> Self {
        Self {
            pool: bus_pool,
            clock,
            hits: AtomicU32::new(0),
        }
    }

    /// Runs after the COMMIT of a hit, which is saved then and holds no lock. At most 1,000 rows keep
    /// it short.
    async fn delete_old_windows(&self, now: OffsetDateTime) {
        let delete = sqlx::query("DELETE FROM rate_limits WHERE window_ends_at <= ? LIMIT 1000")
            .bind(now)
            .execute(&self.pool);
        // The hit counts already. What is left goes with a later delete.
        let _ = delete.await;
    }
}

impl LimitStore for MySqlStore {
    fn hit<'a>(&'a self, key: &'a str, window: Duration) -> DbFuture<'a, Hit> {
        Box::pin(async move {
            // DATETIME(3) rounds, so the window could last longer than it should.
            let now = self.clock.now().truncate_to_millisecond();
            let hit = retry(|| {
                with_transaction(&self.pool, |tx| Box::pin(count_hit(tx, key, now, window)))
            })
            .await?;

            let number = self.hits.fetch_add(1, Ordering::Relaxed).wrapping_add(1);
            if number.is_multiple_of(DELETE_EVERY) {
                self.delete_old_windows(now).await;
            }
            Ok(hit)
        })
    }

    fn undo<'a>(&'a self, key: &'a str) -> DbFuture<'a, ()> {
        Box::pin(async move {
            sqlx::query("UPDATE rate_limits SET hits = hits - 1 WHERE limit_key = ? AND hits > 0")
                .bind(key)
                .execute(&self.pool)
                .await?;
            Ok(())
        })
    }
}

/// The upsert keeps the row locked until COMMIT, so the read gives the count of this very hit.
async fn count_hit(
    tx: &mut Tx<'_>,
    key: &str,
    now: OffsetDateTime,
    window: Duration,
) -> Result<Hit, AppError> {
    // MySQL sets the columns from left to right: `hits` still sees the old end of the window.
    sqlx::query(
        "INSERT INTO rate_limits (limit_key, hits, window_ends_at) VALUES (?, 1, ?) AS new
         ON DUPLICATE KEY UPDATE
           hits = IF(rate_limits.window_ends_at <= ?, 1, rate_limits.hits + 1),
           window_ends_at =
             IF(rate_limits.window_ends_at <= ?, new.window_ends_at, rate_limits.window_ends_at)",
    )
    .bind(key)
    .bind(now + window)
    .bind(now)
    .bind(now)
    .execute(&mut **tx)
    .await?;

    let (count, ends_at): (u32, OffsetDateTime) =
        sqlx::query_as("SELECT hits, window_ends_at FROM rate_limits WHERE limit_key = ?")
            .bind(key)
            .fetch_one(&mut **tx)
            .await?;
    Ok(Hit {
        count,
        // The upsert leaves no window that has ended, so this is never under 0.
        resets_in: (ends_at - now).unsigned_abs(),
    })
}
