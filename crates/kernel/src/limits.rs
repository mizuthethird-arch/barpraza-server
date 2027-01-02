//! Places for work that needs much memory: the checks of passwords and PINs, and the pictures.

use std::sync::Arc;
use std::time::Duration;

use tokio::sync::{Mutex, Semaphore, SemaphorePermit};
use tokio::time::timeout;

use crate::db::{DbFuture, DbPool, Tx, begin, end};
use crate::error::{AppError, ErrorCode};
use crate::workers::guarded_blocking;

const MAX_WAIT: Duration = Duration::from_secs(10);
const RETRY_AFTER_SECONDS: u32 = 10;

/// The code of MySQL when the wait for a row was too long.
const MYSQL_LOCK_WAIT_TIMEOUT: u16 = 1205;
/// Others wait for the place, so its holder waits less for a row. `clean_up` of the pool takes the
/// setting back.
const BEGIN_WITH_SHORT_WAIT: &str = "SET SESSION innodb_lock_wait_timeout = 3; BEGIN";

static PASSWORD_PLACES: Semaphore = Semaphore::const_new(3);
/// The numbers for the callers that wait for a password place.
static PASSWORD_LINE: Semaphore = Semaphore::const_new(100);
static PIN_PLACES: Semaphore = Semaphore::const_new(1);
static PICTURE_PLACES: Semaphore = Semaphore::const_new(1);

/// The line is full, or the wait was too long.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Busy;

impl From<Busy> for AppError {
    fn from(_busy: Busy) -> Self {
        Self::new(ErrorCode::Unavailable, "Too busy. Try again in a moment.")
            .retry_after(RETRY_AFTER_SECONDS)
    }
}

/// Turns a wait for a row that was too long into `Busy`. Any other error stays as it is.
pub(crate) fn busy_after_lock_timeout(error: AppError) -> AppError {
    if error.mysql_code() == Some(MYSQL_LOCK_WAIT_TIMEOUT) {
        Busy.into()
    } else {
        error
    }
}

/// A place for the checks of one request. It is free again when this is dropped and no check runs.
#[derive(Debug)]
pub struct HashPlace {
    /// Locked by a running check, which so keeps the place also when its caller has gone.
    permit: Arc<Mutex<SemaphorePermit<'static>>>,
}

impl HashPlace {
    /// Runs one hash or check on the blocking pool. One place runs one check at a time.
    /// After a call that was dropped, the next one waits until the check of that call has ended.
    /// A panic is an internal error with the cause `panic`.
    pub async fn run<T>(&self, work: impl FnOnce() -> T + Send + 'static) -> Result<T, AppError>
    where
        T: Send + 'static,
    {
        let permit = self.permit.clone().lock_owned().await;
        guarded_blocking(move || {
            let _permit = permit;
            work()
        })
        .await
    }

    /// As `db::with_transaction`, but a wait for a row is over after 3 s, and the answer is `Busy`.
    /// Every transaction that runs while a place is held starts here.
    ///
    /// The 3 s count for each statement, and MySQL can take up to 4 s by the clock. Before that the
    /// call waits up to 5 s for a connection. `work` passes on the error of such a wait (1205).
    ///
    /// A deadlock goes back to the caller: `deadlock::retry` stands around this call.
    pub async fn with_transaction<'a, T>(
        &self,
        pool: &DbPool,
        work: impl for<'c> FnOnce(&'c mut Tx<'a>) -> DbFuture<'c, T> + Send,
    ) -> Result<T, AppError> {
        let mut tx = begin(pool, BEGIN_WITH_SHORT_WAIT).await?;
        let result = work(&mut tx).await;
        end(tx, result).await.map_err(busy_after_lock_timeout)
    }
}

/// For sign-in, registration, reset and invitation: 3 places, 100 callers wait, each at most 10 s.
pub async fn password_place() -> Result<HashPlace, Busy> {
    // It fails while others wait, so nobody jumps the line.
    if let Ok(permit) = PASSWORD_PLACES.try_acquire() {
        return Ok(hash_place(permit));
    }
    let _number = PASSWORD_LINE.try_acquire().map_err(|_| Busy)?;
    wait_for_one_of(&PASSWORD_PLACES).await
}

/// For the PIN checks of paired devices: 1 place of its own, a wait of at most 10 s.
pub async fn pin_place() -> Result<HashPlace, Busy> {
    wait_for_one_of(&PIN_PLACES).await
}

async fn wait_for_one_of(places: &'static Semaphore) -> Result<HashPlace, Busy> {
    match timeout(MAX_WAIT, places.acquire()).await {
        Ok(Ok(permit)) => Ok(hash_place(permit)),
        _ => Err(Busy),
    }
}

fn hash_place(permit: SemaphorePermit<'static>) -> HashPlace {
    HashPlace {
        permit: Arc::new(Mutex::new(permit)),
    }
}

/// Runs one picture at a time on the blocking pool. A panic is an internal error, as in `run`.
/// The wait has no end. A caller that waits holds the bytes of its file, so it limits its own line.
pub async fn picture_decode<T>(work: impl FnOnce() -> T + Send + 'static) -> Result<T, AppError>
where
    T: Send + 'static,
{
    let permit = PICTURE_PLACES.acquire().await;
    let permit = permit.map_err(|closed| AppError::internal(closed.into()))?;
    guarded_blocking(move || {
        let _permit = permit;
        work()
    })
    .await
}
