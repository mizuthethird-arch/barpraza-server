//! Which function gets which event, and the work that waits for a commit.

use std::collections::{HashMap, HashSet};
use std::error::Error;
use std::fmt;
use std::sync::Arc;

use contracts::events::asyncapi;

use crate::db::Tx;
use crate::error::AppError;
use crate::messaging::consumer::{Mode, Subscriber};

/// The length of the column `queue` on the bus.
const LONGEST_QUEUE_NAME: usize = 100;

/// A queue of a module, with a function for each type of event.
///
/// `Subscriptions::new("ordering.payments", Mode::One).on("payment.succeeded", paid)`
pub struct Subscriptions {
    pub queue: String,
    pub mode: Mode,
    /// Each event type with its function, as it was given.
    subscribers: Vec<(String, Subscriber)>,
}

/// The event types that a queue listens to. A queue of `consume_without_inbox` writes its own.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Listener {
    pub queue: String,
    pub types: Vec<String>,
}

impl Subscriptions {
    pub fn new(queue: &str, mode: Mode) -> Self {
        Self {
            queue: queue.to_string(),
            mode,
            subscribers: Vec::new(),
        }
    }

    /// Adds the function for one type. `routes` refuses a wrong type.
    pub fn on(mut self, event_type: &str, subscriber: Subscriber) -> Self {
        self.subscribers.push((event_type.to_string(), subscriber));
        self
    }

    /// For `routes`, with every type as it was given.
    pub fn listener(&self) -> Listener {
        let types = self.subscribers.iter().map(|(name, _)| name.clone());
        Listener {
            queue: self.queue.clone(),
            types: types.collect(),
        }
    }

    /// One function for `consume`: it gives each event to the function of its type.
    /// An event without a function fails as `unknown_event`.
    pub fn subscriber(&self) -> Subscriber {
        let subscribers: HashMap<String, Subscriber> = self.subscribers.iter().cloned().collect();
        Arc::new(move |event, tx| match subscribers.get(&event.event_type) {
            Some(subscriber) => subscriber(event, tx),
            None => {
                let error = UnknownEvent(event.event_type.clone());
                Box::pin(async { Err(AppError::internal(Box::new(error))) })
            }
        })
    }
}

/// The queue has no function for this event type. The worker knows the error by its type.
#[derive(Debug)]
pub(crate) struct UnknownEvent(String);

impl fmt::Display for UnknownEvent {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "the queue has no function for {}", self.0)
    }
}

impl Error for UnknownEvent {}

/// The queues of each event type, for `start_relay`. For the start of the server: `modules` has one
/// list of listeners for each module.
///
/// It refuses an event type that the contracts do not have, also a pattern, a type twice in a queue
/// or in two queues of one module, a queue name outside of `[a-z0-9._]{1,100}`, and a queue name that
/// stands twice in the server. The inbox of a module keeps only the id of an event, so its second
/// queue would lose the event. Two workers of one queue would take the events from each other.
pub fn routes(modules: &[Vec<Listener>]) -> Result<HashMap<String, Vec<String>>, AppError> {
    let document = asyncapi().map_err(|error| AppError::internal(error.into()))?;
    let known = &document["components"]["messages"];
    let mut routes: HashMap<String, Vec<String>> = HashMap::new();
    let mut queues = HashSet::new();
    for module in modules {
        let mut types_of_module = HashSet::new();
        for Listener { queue, types } in module {
            if !is_queue_name(queue) {
                return refuse(format!("the queue name {queue} is not [a-z0-9._]{{1,100}}"));
            }
            if !queues.insert(queue) {
                return refuse(format!("the queue {queue} stands twice"));
            }
            for event_type in types {
                if known.get(event_type).is_none() {
                    return refuse(format!("{queue}: there is no event {event_type}"));
                }
                if !types_of_module.insert(event_type) {
                    return refuse(format!("{queue}: its module has {event_type} twice"));
                }
                let queues_of_type = routes.entry(event_type.clone()).or_default();
                queues_of_type.push(queue.clone());
            }
        }
    }
    Ok(routes)
}

fn is_queue_name(name: &str) -> bool {
    (1..=LONGEST_QUEUE_NAME).contains(&name.len())
        && name
            .bytes()
            .all(|byte| matches!(byte, b'a'..=b'z' | b'0'..=b'9' | b'.' | b'_'))
}

fn refuse<T>(reason: String) -> Result<T, AppError> {
    Err(AppError::internal(reason.into()))
}

/// Starts `work` in a task of its own once the transaction of `with_transaction` is saved.
/// `with_transaction` does not wait for its end. After a rollback it is dropped, with all that it
/// holds. It is also lost when the process ends, or when the transaction is saved but the answer to
/// COMMIT is lost: only for work that may be lost.
pub fn after_commit(tx: &mut Tx<'_>, work: impl Future<Output = ()> + Send + 'static) {
    tx.after_commit.push(Box::pin(work));
}
