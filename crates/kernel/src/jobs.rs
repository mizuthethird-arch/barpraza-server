//! Repeated jobs, and a lock for work that only one server may do.

mod daily;
mod moments;
mod night;
mod server_lock;

pub use daily::{Counts, daily_job, first_run_at};
pub use night::{NightJob, at_madrid_time};
pub use server_lock::with_lock;

use std::sync::Arc;
use std::time::Duration;

use tokio::sync::watch;
use tokio::time::{Instant, timeout_at};

use crate::error::AppError;
use crate::workers::{Worker, guarded, supervise};

/// How long a daily job waits for its row in the bus, and `with_lock` for the release.
const DATABASE_LIMIT: Duration = Duration::from_secs(5);

/// The handle of a job. It only stops it: a job whose handle is dropped goes on.
pub struct JobRun {
    /// None for a job that is off.
    running: Option<Running>,
}

struct Running {
    worker: Worker,
    stop: StopSignal,
}

impl JobRun {
    /// Waits for the run in progress, and ends at once while the job waits for its next one. After
    /// `first_run_at` a daily job reads the bus before its first wait: that holds it up to 5 s.
    ///
    /// It has no limit in time: a run that hangs holds it. The shutdown sets the limit.
    /// Never call it from a run of the same job: it would wait for itself.
    pub async fn stop(&self) {
        let Some(job) = &self.running else { return };
        // First the worker: otherwise it would start another round after the one that ends here.
        job.worker.ask_to_stop();
        job.stop.0.send_replace(true);
        job.worker.stop().await;
    }
}

/// Tells a job that waits that it should stop. The job holds a sender of its own, so the signal
/// stays open when the `JobRun` is dropped: a closed one would end every wait at once.
#[derive(Clone)]
struct StopSignal(watch::Sender<bool>);

impl StopSignal {
    /// True when `time` has come, false when the job should stop.
    async fn wait_until(&self, time: Instant) -> bool {
        let mut stop = self.0.subscribe();
        let stopped = stop.wait_for(|stop| *stop);
        timeout_at(time, stopped).await.is_err()
    }

    /// As `wait_until`, from now on.
    async fn wait(&self, time: Duration) -> bool {
        self.wait_until(Instant::now() + time).await
    }
}

/// Calls `round` again and again until the job should stop. Each round waits for its time with the
/// signal, and then runs the work once.
fn start_job<R>(name: &str, round: impl Fn(StopSignal) -> R + Send + Sync + 'static) -> JobRun
where
    R: Future<Output = ()> + Send + 'static,
{
    let stop = StopSignal(watch::Sender::new(false));
    let in_round = stop.clone();
    let worker = supervise(name, move || round(in_round.clone()));
    JobRun {
        running: Some(Running { worker, stop }),
    }
}

/// Runs the work once. A panic is a failed run: it does not reach the round.
async fn run_once<T, R>(work: Arc<impl Fn() -> R + Send + Sync + 'static>) -> Result<T, AppError>
where
    T: Send + 'static,
    R: Future<Output = Result<T, AppError>> + Send + 'static,
{
    // `work()` is called inside, because it can panic too.
    guarded(async move { work().await }).await
}

/// Runs `run` again and again: the first time after one interval, then an interval after the end of
/// the run before. A run that fails is logged, and the next one comes all the same.
pub fn worker<R>(
    name: &str,
    interval: Duration,
    run: impl Fn() -> R + Send + Sync + 'static,
) -> JobRun
where
    R: Future<Output = Result<(), AppError>> + Send + 'static,
{
    let (job, run) = (name.to_string(), Arc::new(run));
    start_job(name, move |stop| {
        let (job, run) = (job.clone(), run.clone());
        async move {
            if !stop.wait(interval).await {
                return;
            }
            if let Err(error) = run_once(run).await {
                // The code and not the text, which can hold personal data.
                tracing::error!(job, error = error.code.as_str(), "job failed");
            }
        }
    })
}
