//! The worker of a queue: it takes events, waits, and tells of an outage. What happens with an event
//! is the part of its `Handler`.
//!
//! An event goes through three steps, each with a connection of its own: a place takes it on the bus,
//! the handler gives it to the subscriber, and the last step removes it or writes its next try.

use std::collections::BTreeSet;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use contracts::events::{self, EventEnvelope, EventError};
use tokio::sync::{Notify, watch};
use tokio::time::{Instant, sleep, timeout};

use super::attempt::{Failure, NotStarted, Tried};
use super::consumer::Mode;
use super::queue_rows::{self, Message, Next, Taken, WAIT_AFTER_NO_START};
use super::relay::signal;
use crate::db::{DbFuture, DbPool};
use crate::error::AppError;
use crate::workers::{Worker, lock, supervise};

/// The longest wait of a place without an event, for a signal that was lost.
const FALLBACK_POLL: Duration = Duration::from_secs(5);

/// The wait of a place after an error that was not the one of a subscriber.
const PAUSE_AFTER_ERROR: Duration = Duration::from_secs(1);

/// How long each step on the bus may take.
const BUS_LIMIT: Duration = Duration::from_secs(5);

/// What the worker does with the events of its queue.
pub(super) trait Handler: Send + Sync + 'static {
    /// Gives the event to the subscriber. The outer error is one of our own steps: the event comes
    /// again, and no try is counted.
    fn handle(&self, delivery: Delivery) -> DbFuture<'static, Tried>;

    /// The wait for the next try, after a failure with `attempts` failed tries before it. `None`: the
    /// event is dead.
    fn wait_after(&self, failure: &Failure, attempts: u32) -> Option<Duration>;

    /// The bus answers again after an outage, also after one at the start.
    fn on_back(&self) {}
}

/// An event that fits its contract.
pub(super) struct Delivery {
    /// The id of the row. It decides about a repeat.
    pub message_id: String,
    pub event: EventEnvelope,
    pub taken_at: Instant,
}

/// The running worker of one queue.
pub struct Consumer {
    queue: Arc<QueueWorker>,
    places: Vec<(Worker, Arc<Place>)>,
}

/// What all places of one queue share.
struct QueueWorker {
    name: String,
    bus: DbPool,
    mode: Mode,
    handler: Box<dyn Handler>,
    /// Two places at the same moment could take two events of one order.
    taking: tokio::sync::Mutex<()>,
    /// The steps that failed and have not worked since. Empty: no outage.
    failed_steps: Mutex<BTreeSet<Step>>,
    signal: Arc<Notify>,
    stop: watch::Sender<bool>,
}

/// Handles one event at a time.
#[derive(Default)]
struct Place {
    /// Its event, until the last step has worked. It outlives a round that panics.
    taken: Mutex<Option<Taken>>,
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Step {
    Take,
    Handle,
    Finish,
}

/// Starts one supervised worker for each place, `consumer.<queue>.<number>`. A paused queue has none,
/// and the log says so.
pub(super) fn start(
    name: &str,
    bus: DbPool,
    mode: Mode,
    is_paused: bool,
    handler: impl Handler,
) -> Consumer {
    if is_paused {
        tracing::warn!(queue = name, "the queue is paused, its events wait");
    }
    let number = match mode {
        _ if is_paused => 0,
        Mode::One | Mode::HoldOrder => 1,
        Mode::PerOrder(number) => number,
    };
    let queue = Arc::new(QueueWorker {
        name: name.to_string(),
        bus,
        mode,
        handler: Box::new(handler),
        taking: tokio::sync::Mutex::default(),
        failed_steps: Mutex::default(),
        signal: signal(name),
        stop: watch::Sender::new(false),
    });
    let places = (1..=number)
        .map(|number| start_place(&queue, number))
        .collect();
    Consumer { queue, places }
}

fn start_place(queue: &Arc<QueueWorker>, number: usize) -> (Worker, Arc<Place>) {
    let place = Arc::new(Place::default());
    let (queue, in_round) = (queue.clone(), place.clone());
    let worker = supervise(&format!("consumer.{}.{number}", queue.name), move || {
        let (queue, place) = (queue.clone(), in_round.clone());
        async move { queue.run_round(&place).await }
    });
    (worker, place)
}

impl Consumer {
    /// Takes no new event, ends those in progress and gives the leases back.
    pub async fn stop(&self) {
        // All of them first: the places end at the same time and not one after the other.
        for (worker, _) in &self.places {
            worker.ask_to_stop();
        }
        self.queue.stop.send_replace(true);
        for (worker, _) in &self.places {
            worker.stop().await;
        }
        // Left over only by a round that died or that could not reach the bus.
        for (_, place) in &self.places {
            if self.queue.give_back(place).await.is_err() {
                // The others would wait for the bus too. `clear_leases` does it at the next start.
                return;
            }
        }
    }
}

impl QueueWorker {
    /// Handles one event, or waits when there is none.
    async fn run_round(&self, place: &Place) {
        if let Err(error) = self.handle_next(place).await {
            let is_not_started = error.cause().is_some_and(|cause| cause.is::<NotStarted>());
            if is_not_started && let Some(taken) = lock(&place.taken).as_mut() {
                taken.wait = WAIT_AFTER_NO_START;
            }
            // When this fails too, the next round does it.
            let _ = self.give_back(place).await;
            let mut stop = self.stop.subscribe();
            let _ = timeout(PAUSE_AFTER_ERROR, stop.wait_for(|stop| *stop)).await;
        }
    }

    /// The error is one of our own steps, and it is logged already.
    async fn handle_next(&self, place: &Place) -> Result<(), AppError> {
        let next = {
            let _only_one = self.taking.lock().await;
            if *self.stop.borrow() {
                return Ok(());
            }
            self.note(Step::Take, None, self.take(place).await)?
        };
        let message = match next {
            Next::Event(message) => message,
            Next::Nothing(wait) => {
                self.wait(wait).await;
                return Ok(());
            }
        };
        // One signal wakes one place. There may be an event for the next one too.
        self.signal.notify_one();

        let id = Some(message.lease.message_id.as_str());
        let tried = match events::parse(&message.event_type, &message.payload) {
            Ok(event) => {
                let delivery = Delivery {
                    message_id: message.lease.message_id.clone(),
                    event,
                    taken_at: message.taken_at,
                };
                self.note(Step::Handle, id, self.handler.handle(delivery).await)?
            }
            // Our own fault: the event may be good.
            Err(error @ EventError::Document(_)) => {
                let error = AppError::internal(error.into());
                return self.note(Step::Handle, id, Err(error));
            }
            Err(error) => Err(Failure::of_bad_event(&error)),
        };
        self.note(Step::Finish, id, self.finish(&message, tried).await)?;
        *lock(&place.taken) = None;
        Ok(())
    }

    async fn take(&self, place: &Place) -> Result<Next, AppError> {
        self.give_back(place).await?;
        let next = queue_rows::take_next(&self.bus, &self.name, self.mode, &place.taken);
        within_limit(next).await
    }

    /// Gives back the event that this place has taken and not finished, when there is one.
    async fn give_back(&self, place: &Place) -> Result<(), AppError> {
        let taken = lock(&place.taken).clone();
        if let Some(taken) = taken {
            within_limit(queue_rows::give_back(&self.bus, &self.name, &taken)).await?;
            *lock(&place.taken) = None;
        }
        Ok(())
    }

    /// Writes the end of a try to the bus, and then to the log.
    async fn finish(&self, message: &Message, tried: Tried) -> Result<(), AppError> {
        let (bus, queue, lease) = (&self.bus, self.name.as_str(), &message.lease);
        let Err(failure) = tried else {
            return within_limit(queue_rows::remove(bus, queue, lease)).await;
        };
        let wait = self.handler.wait_after(&failure, message.attempts);
        let Failure { kind, cause } = failure;
        match wait {
            Some(wait) => {
                within_limit(queue_rows::retry_after(bus, queue, lease, kind, wait)).await?;
            }
            None => within_limit(queue_rows::set_dead(bus, queue, lease, kind)).await?,
        }

        let (id, event_type) = (&lease.message_id, &message.event_type);
        let attempt = message.attempts + 1;
        // `?` keeps a cause with line breaks on one line, and the scrub hides a quoted secret whole.
        tracing::warn!(
            queue,
            id,
            event_type,
            attempt,
            kind,
            ?cause,
            "an event failed"
        );
        if wait.is_none() {
            tracing::error!(queue, id, event_type, attempt, kind, "an event is dead");
        }
        Ok(())
    }

    /// Until the relay gives its signal, the next event is due or the worker stops.
    async fn wait(&self, time: Option<Duration>) {
        let time = time.map_or(FALLBACK_POLL, |time| time.min(FALLBACK_POLL));
        let mut stop = self.stop.subscribe();
        tokio::select! {
            () = self.signal.notified() => {}
            () = sleep(time) => {}
            _ = stop.wait_for(|stop| *stop) => {}
        }
    }

    /// One line at the start of an outage and one at its end, also with several places. A step that
    /// failed must work again: an empty poll of the bus says nothing about the module.
    ///
    /// `id` is the event of the step; the taking has none. The first line names it, because an event
    /// that fails at our own step each time never becomes dead.
    fn note<T>(
        &self,
        step: Step,
        id: Option<&str>,
        result: Result<T, AppError>,
    ) -> Result<T, AppError> {
        let (was_down, has_changed, is_down) = {
            let mut failed = lock(&self.failed_steps);
            let was_down = !failed.is_empty();
            let has_changed = match &result {
                Ok(_) => failed.remove(&step),
                Err(_) => failed.insert(step),
            };
            (was_down, has_changed, !failed.is_empty())
        };
        let queue = self.name.as_str();
        match &result {
            Err(error) if !was_down => {
                let cause = error.cause_text();
                tracing::error!(queue, id, ?cause, "the worker cannot handle events");
            }
            Ok(_) if was_down && !is_down => tracing::info!(queue, "the worker works again"),
            _ => {}
        }
        if step == Step::Take && has_changed && result.is_ok() {
            self.handler.on_back();
        }
        result
    }
}

async fn within_limit<T>(step: impl Future<Output = Result<T, AppError>>) -> Result<T, AppError> {
    timeout(BUS_LIMIT, step).await.unwrap_or_else(|_| {
        let cause = format!("the bus gave no answer for {BUS_LIMIT:?}");
        Err(AppError::internal(cause.into()))
    })
}
