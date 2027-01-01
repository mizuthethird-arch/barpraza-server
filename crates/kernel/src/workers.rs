//! Workers that survive a panic: the subscribers, the relays and the jobs.

use std::collections::VecDeque;
use std::panic;
use std::sync::{Arc, Mutex, MutexGuard, Once, PoisonError};
use std::time::Duration;

use tokio::sync::{oneshot, watch};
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
    /// again.
    pub async fn stop(&self) {
        self.state.stop.send_replace(true);
        // The worker holds the only receiver until it has ended.
        self.state.stop.closed().await;
    }

    /// Ends the task of the worker and its running round from outside, as a fault would.
    /// It starts again after 1 s, and never before the old round has ended.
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
    /// than 3 times in the last minute.
    pub fn stopped() -> Vec<String> {
        lock(&WORKERS)
            .iter()
            .filter(|worker| lock(&worker.progress).is_in_trouble())
            .map(|worker| worker.name.clone())
            .collect()
    }
}

/// What the handle, the list and the task of one worker share.
struct WorkerState {
    name: String,
    /// Becomes true when the worker should end.
    stop: watch::Sender<bool>,
    progress: Mutex<Progress>,
}

#[derive(Default)]
struct Progress {
    /// Ends the newest round.
    round: Option<AbortHandle>,
    pausing: bool,
    panics: u64,
    /// The times of the newest restarts, never more than `TOO_MANY_RESTARTS`.
    restarts: VecDeque<Instant>,
}

impl Progress {
    fn add_restart(&mut self) {
        if self.restarts.len() == TOO_MANY_RESTARTS {
            self.restarts.pop_front();
        }
        self.restarts.push_back(Instant::now());
    }

    fn is_in_trouble(&self) -> bool {
        let too_many = self.restarts.len() == TOO_MANY_RESTARTS
            && self
                .restarts
                .iter()
                .all(|time| time.elapsed() < RESTART_WINDOW);
        self.pausing || too_many
    }
}

/// Registers a worker in `Workers` and calls `round` again and again, each in its own task.
/// A panic ends only its round, and the next one starts 1 s later. All waiting goes through `tokio::time`.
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
            pause(&worker, &mut stop_wanted).await;
        }
    }
    lock(&WORKERS).retain(|other| !Arc::ptr_eq(other, &worker));
}

/// Runs one round. The error says that it ended in a panic or by `abort()`.
async fn run_round<F, R>(worker: &WorkerState, round: Arc<F>) -> Result<(), JoinError>
where
    F: Fn() -> R + Send + Sync + 'static,
    R: Future<Output = ()> + Send + 'static,
{
    let mut task = {
        // Locked until the new round is known: an `abort()` must not meet the old one.
        let mut progress = lock(&worker.progress);
        // `round()` is called inside the task, because it can panic too.
        let task = GuardedTask::spawn(async move { round().await });
        progress.round = Some(task.handle.abort_handle());
        task
    };
    let result = task.result().await;
    task.all_ended().await;
    if result.as_ref().is_err_and(JoinError::is_panic) {
        lock(&worker.progress).panics += 1;
    }
    result
}

/// Waits before the next round, or until the worker should stop.
async fn pause(worker: &WorkerState, stop_wanted: &mut watch::Receiver<bool>) {
    lock(&worker.progress).pausing = true;
    let starts_again = timeout(PAUSE, stop_wanted.wait_for(|stop| *stop))
        .await
        .is_err();

    let mut progress = lock(&worker.progress);
    progress.pausing = false;
    if starts_again {
        progress.add_restart();
    }
}

/// Runs `work` in its own task. A panic becomes an internal `AppError` with the cause `panic` and
/// one log line with the name of the worker and the place in the code. The text of the panic goes
/// neither to the log nor to stderr. All other panics are printed as before.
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
    match GuardedTask::spawn(work).result().await {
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

/// Where the work panicked. The hook writes it, and the caller logs it.
type PanicPlace = Arc<Mutex<Option<String>>>;

struct GuardedState {
    panic_place: PanicPlace,
    /// Keeps the state of the caller alive until this work has ended.
    _caller: Option<Arc<GuardedState>>,
    /// Dropped with the state, which the receiver in `GuardedTask` notices.
    _alive: oneshot::Sender<()>,
}

/// Work in a task of its own. It ends when this is dropped.
struct GuardedTask<T> {
    handle: JoinHandle<T>,
    panic_place: PanicPlace,
    alive: oneshot::Receiver<()>,
}

impl<T: Send + 'static> GuardedTask<T> {
    fn spawn(work: impl Future<Output = T> + Send + 'static) -> Self {
        install_panic_hook();
        let panic_place = PanicPlace::default();
        let (alive_sender, alive) = oneshot::channel();
        let state = Arc::new(GuardedState {
            panic_place: panic_place.clone(),
            _caller: GUARDED.try_with(Arc::clone).ok(),
            _alive: alive_sender,
        });
        let work = GUARDED.scope(state, work).instrument(Span::current());
        Self {
            handle: tokio::spawn(work),
            panic_place,
            alive,
        }
    }

    /// Waits for the work and logs its panic.
    async fn result(&mut self) -> Result<T, JoinError> {
        let result = (&mut self.handle).await;
        if result.as_ref().is_err_and(JoinError::is_panic) {
            let place = lock(&self.panic_place).take();
            let place = place.as_deref().unwrap_or("unknown");
            // Never the `JoinError`: it holds the text of the panic.
            tracing::error!(place, "guarded work panicked");
        }
        result
    }

    /// Waits until the guarded work inside of this work has ended too. An aborted round gives it
    /// up, but work that blocks its thread goes on for a while.
    async fn all_ended(&mut self) {
        // Nothing is ever sent: the error comes when the last state is dropped.
        let _ = (&mut self.alive).await;
    }
}

impl<T> Drop for GuardedTask<T> {
    fn drop(&mut self) {
        self.handle.abort();
    }
}

/// Keeps the text of a panic in guarded work out of stderr. All others go to the hook before.
fn install_panic_hook() {
    static INSTALLED: Once = Once::new();

    INSTALLED.call_once(|| {
        let print = panic::take_hook();
        panic::set_hook(Box::new(move |info| {
            let place = info.location().map(ToString::to_string);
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
