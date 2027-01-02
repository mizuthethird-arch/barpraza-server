//! Workers that survive a panic: the subscribers, the relays and the jobs.

use std::cell::Cell;
use std::collections::VecDeque;
use std::panic::{self, AssertUnwindSafe};
use std::sync::{Arc, Mutex, MutexGuard, Once, PoisonError};
use std::time::Duration;

use tokio::sync::{mpsc, watch};
use tokio::task::{AbortHandle, JoinError, JoinHandle};
use tokio::time::{Instant, timeout};
use tracing::{Instrument, Span};

use crate::error::AppError;

/// How long a worker waits before it starts again.
const PAUSE: Duration = Duration::from_secs(1);
/// A worker that started again this often within `RESTART_WINDOW` is named in `stopped()`.
const TOO_MANY_RESTARTS: usize = 4;
const RESTART_WINDOW: Duration = Duration::from_secs(60);

/// The workers that should run in this process.
static WORKERS: Mutex<Vec<Arc<WorkerState>>> = Mutex::new(Vec::new());

/// The handle of a worker. It only steers it: a worker whose handle is dropped goes on.
pub struct Worker {
    state: Arc<WorkerState>,
}

impl Worker {
    /// Ends the worker after the round in progress, or at once while it waits. It does not start
    /// again. Never call it from a round of the same worker: it would wait for itself.
    pub async fn stop(&self) {
        self.ask_to_stop();
        // The worker holds the only receiver until it has ended.
        self.state.stop.closed().await;
    }

    /// As `stop()`, without waiting for the end.
    pub(crate) fn ask_to_stop(&self) {
        self.state.stop.send_replace(true);
    }

    /// Ends the running round from outside, as a fault would. The worker starts again after 1 s, and
    /// never before the old round has ended. In the pause it changes nothing.
    pub fn abort(&self) {
        if let Some(round) = &lock(&self.state.progress).round {
            round.abort();
        }
    }

    /// The rounds that ended in a panic.
    pub fn panics(&self) -> u64 {
        lock(&self.state.progress).panics
    }
}

/// The list of the workers that should run in this process.
#[derive(Clone, Copy)]
pub struct Workers;

impl Workers {
    /// The names of the workers that should run and do not, and of those that started again more
    /// than 3 times in the last minute. A round that ended well but left guarded work behind that
    /// blocks its thread holds its worker back without a name here.
    pub fn stopped() -> Vec<String> {
        lock(&WORKERS)
            .iter()
            .filter(|worker| worker.stop.is_closed() || lock(&worker.progress).is_in_trouble())
            .map(|worker| worker.name.clone())
            .collect()
    }
}

/// What the handle, the list and the task of one worker share.
struct WorkerState {
    name: String,
    /// Becomes true when the worker should end. Its task holds the only receiver: closed while the
    /// worker is in the list means that the task has died.
    stop: watch::Sender<bool>,
    progress: Mutex<Progress>,
}

#[derive(Default)]
struct Progress {
    /// Ends the newest round.
    round: Option<AbortHandle>,
    /// The newest round ended in a panic or by `abort()`, and the next one has not started.
    is_down: bool,
    panics: u64,
    /// The times of the newest restarts, never more than `TOO_MANY_RESTARTS`.
    restarts: VecDeque<Instant>,
}

impl Progress {
    fn start_round(&mut self, round: AbortHandle) {
        self.round = Some(round);
        if self.is_down {
            self.is_down = false;
            if self.restarts.len() == TOO_MANY_RESTARTS {
                self.restarts.pop_front();
            }
            self.restarts.push_back(Instant::now());
        }
    }

    fn end_round(&mut self, error: &JoinError) {
        self.is_down = true;
        if error.is_panic() {
            self.panics += 1;
        }
    }

    fn is_in_trouble(&self) -> bool {
        let too_many = self.restarts.len() == TOO_MANY_RESTARTS
            && self
                .restarts
                .iter()
                .all(|time| time.elapsed() < RESTART_WINDOW);
        self.is_down || too_many
    }
}

/// Registers a worker in `Workers` and calls `round` again and again, each in its own task.
/// A panic ends only its round, and the next one starts 1 s later, by the clock of `tokio::time`.
/// A round that ends well is followed at once, so the round itself must wait for its work.
pub fn supervise<F, R>(name: &str, round: F) -> Worker
where
    F: Fn() -> R + Send + Sync + 'static,
    R: Future<Output = ()> + Send + 'static,
{
    let (stop, stop_wanted) = watch::channel(false);
    let state = Arc::new(WorkerState {
        name: name.to_string(),
        stop,
        progress: Mutex::default(),
    });
    // The level `error` keeps the name on every line that is written.
    let span = tracing::error_span!("worker", name);
    tokio::spawn(run_worker(stop_wanted, state.clone(), Arc::new(round)).instrument(span));
    lock(&WORKERS).push(state.clone());
    Worker { state }
}

/// `stop_wanted` is the first parameter, so it is dropped last: `stop()` waits for that.
async fn run_worker<F, R>(
    mut stop_wanted: watch::Receiver<bool>,
    worker: Arc<WorkerState>,
    round: Arc<F>,
) where
    F: Fn() -> R + Send + Sync + 'static,
    R: Future<Output = ()> + Send + 'static,
{
    while !*stop_wanted.borrow() {
        let result = run_round(&worker, round.clone()).await;
        if result.is_err() {
            // Ends early when the worker should stop.
            let _ = timeout(PAUSE, stop_wanted.wait_for(|stop| *stop)).await;
        }
    }
    lock(&WORKERS).retain(|other| !Arc::ptr_eq(other, &worker));
}

/// Runs one round and waits for the guarded work inside of it. The error says that the round ended
/// in a panic or by `abort()`.
async fn run_round<F, R>(worker: &WorkerState, round: Arc<F>) -> Result<(), JoinError>
where
    F: Fn() -> R + Send + Sync + 'static,
    R: Future<Output = ()> + Send + 'static,
{
    let (in_round, mut all_ended) = mpsc::channel(1);
    let task = {
        // Locked until the new round is known: an `abort()` must not meet the old one.
        let mut progress = lock(&worker.progress);
        // `round()` is called inside the task, because it can panic too.
        let task = GuardedTask::spawn(async move { round().await }, Some(in_round));
        progress.start_round(task.work.clone());
        task
    };
    let result = task.result().await;
    if let Err(error) = &result {
        lock(&worker.progress).end_round(error);
    }
    // An aborted round gives its guarded work up, but work that blocks its thread goes on for a
    // while. Nothing is ever sent: this returns when the last sender is dropped.
    all_ended.recv().await;
    result
}

/// Runs `work` in its own task. A panic becomes an internal `AppError` with the cause `panic` and
/// one log line with the name of the worker and the place in the code. The text of the panic goes
/// neither to the log nor to stderr. A round of `supervise` and the work of `guarded_blocking` are
/// guarded too, so their panics are not printed either. All other panics are printed as before.
///
/// The name comes from the tracing span `worker`, level error, field `name`. `supervise` opens it;
/// outside of a worker `guarded` takes the span of its caller.
///
/// Work that blocks its thread cannot be ended from outside: `abort()` ends it only when it waits.
pub async fn guarded<T>(
    work: impl Future<Output = Result<T, AppError>> + Send + 'static,
) -> Result<T, AppError>
where
    T: Send + 'static,
{
    let in_round = GUARDED.try_with(|caller| caller.in_round.clone());
    let task = GuardedTask::spawn(work, in_round.ok().flatten());
    match task.result().await {
        Ok(result) => result,
        Err(error) if error.is_panic() => Err(AppError::internal("panic".into())),
        // Only the end of the runtime ends the task while somebody waits for it.
        Err(_) => Err(AppError::internal("cancelled".into())),
    }
}

tokio::task_local! {
    /// Set in every guarded task and in no other one. The panic hook knows them by it.
    static GUARDED: Arc<GuardedState>;
}

struct GuardedState {
    /// Where the work panicked. The hook writes it, and `log_panic` reads it.
    panic_place: Mutex<Option<String>>,
    /// Held by a round and all guarded work inside of it: the next round waits until all are gone.
    in_round: Option<mpsc::Sender<()>>,
}

/// Work in a task of its own. It ends when this is dropped.
struct GuardedTask<T> {
    work: AbortHandle,
    /// Goes on when this is dropped: work that was given up can still panic.
    logged: JoinHandle<Result<T, JoinError>>,
}

impl<T: Send + 'static> GuardedTask<T> {
    fn spawn(
        work: impl Future<Output = T> + Send + 'static,
        in_round: Option<mpsc::Sender<()>>,
    ) -> Self {
        install_panic_hook();
        let state = Arc::new(GuardedState {
            panic_place: Mutex::default(),
            in_round,
        });
        let work = GUARDED.scope(state.clone(), work);
        let work = tokio::spawn(work.instrument(Span::current()));
        Self {
            work: work.abort_handle(),
            logged: tokio::spawn(log_panic(work, state).instrument(Span::current())),
        }
    }

    async fn result(mut self) -> Result<T, JoinError> {
        (&mut self.logged).await?
    }
}

impl<T> Drop for GuardedTask<T> {
    fn drop(&mut self) {
        self.work.abort();
    }
}

/// Waits for the work and logs its panic. Not in the hook or in a `Drop`: a log writer that panics
/// there ends the process.
async fn log_panic<T>(work: JoinHandle<T>, state: Arc<GuardedState>) -> Result<T, JoinError> {
    let result = work.await;
    if result.as_ref().is_err_and(JoinError::is_panic) {
        // Never the `JoinError`: it holds the text of the panic.
        log_place(lock(&state.panic_place).take());
    }
    result
}

thread_local! {
    /// True while `guarded_blocking` runs work on this thread, which does not see `GUARDED`.
    static IN_BLOCKING_WORK: Cell<bool> = const { Cell::new(false) };
    /// Where that work panicked. Written by the hook.
    static BLOCKING_PANIC_PLACE: Cell<Option<String>> = const { Cell::new(None) };
}

/// Runs `work` on the blocking pool. It goes on when the caller has gone. A panic is treated as in
/// `guarded`, and its log line is written before the caller gets the error.
pub(crate) async fn guarded_blocking<T>(
    work: impl FnOnce() -> T + Send + 'static,
) -> Result<T, AppError>
where
    T: Send + 'static,
{
    install_panic_hook();
    let span = Span::current();
    let task = tokio::task::spawn_blocking(move || span.in_scope(|| catch_panic(work)));
    // The outer error: the runtime ended before the work began, or the log writer panicked.
    task.await
        .unwrap_or_else(|_| Err(AppError::internal("cancelled".into())))
}

fn catch_panic<T>(work: impl FnOnce() -> T) -> Result<T, AppError> {
    IN_BLOCKING_WORK.set(true);
    // Safe to assert: after a panic nobody sees what the work has left behind.
    let result = panic::catch_unwind(AssertUnwindSafe(work));
    // Taken back in every case: the next work on this thread may be a stranger.
    IN_BLOCKING_WORK.set(false);
    let place = BLOCKING_PANIC_PLACE.take();

    // The dropped error holds the text of the panic.
    result.map_err(|_| {
        log_place(place);
        AppError::internal("panic".into())
    })
}

fn log_place(place: Option<String>) {
    let place = place.as_deref().unwrap_or("unknown");
    tracing::error!(place, "guarded work panicked");
}

/// Keeps the text of a panic in guarded work out of stderr. All others go to the hook before.
fn install_panic_hook() {
    static INSTALLED: Once = Once::new();

    INSTALLED.call_once(|| {
        let print = panic::take_hook();
        panic::set_hook(Box::new(move |info| {
            let place = info.location().map(ToString::to_string);
            if IN_BLOCKING_WORK.get() {
                BLOCKING_PANIC_PLACE.set(place);
                return;
            }
            let kept = GUARDED.try_with(|state| *lock(&state.panic_place) = place);
            if kept.is_err() {
                print(info);
            }
        }));
    });
}

/// Locks a mutex, also when a panic poisoned it. All locks of the kernel go through here.
pub fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}
