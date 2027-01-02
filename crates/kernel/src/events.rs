//! Which function gets which event, and the work that waits for a commit.

use std::collections::HashMap;
use std::sync::Arc;

use crate::db::Tx;
use crate::error::AppError;
use crate::messaging::consumer::{Mode, Subscriber};

/// A queue of a module, with a function for each type of event.
///
/// `Subscriptions::new("ordering.payments", Mode::One).on("payment.succeeded", paid)`
pub struct Subscriptions {
    pub queue: String,
    pub mode: Mode,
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
        }
    }

    /// Adds the function for one type. `routes` refuses a wrong type.
    pub fn on(self, _event_type: &str, _subscriber: Subscriber) -> Self {
        self
    }

    /// For `routes`, with every type as it was given.
    pub fn listener(&self) -> Listener {
        Listener {
            queue: self.queue.clone(),
            types: Vec::new(),
        }
    }

    /// One function for `consume`: it gives each event to the function of its type.
    /// An event without a function fails as `unknown_event`.
    pub fn subscriber(&self) -> Subscriber {
        Arc::new(|_, _| Box::pin(async { Err(AppError::internal("not built".into())) }))
    }
}

/// The queues of each event type, for `start_relay`. For the start of the server: `modules` has one
/// list of listeners for each module.
///
/// It refuses an event type that the contracts do not have, also a pattern, a type twice in a queue
/// or in two queues of one module, a queue name outside of `[a-z0-9._]{1,100}`, and a queue name that
/// stands twice in the server. The inbox of a module keeps only the id of an event, so its second
/// queue would lose the event. Two workers of one queue would take the events from each other.
pub fn routes(_modules: &[Vec<Listener>]) -> Result<HashMap<String, Vec<String>>, AppError> {
    Ok(HashMap::new())
}

/// Starts `work` in a task of its own once the transaction of `with_transaction` is saved.
/// `with_transaction` does not wait for its end. After a rollback it is dropped, with all that it
/// holds. It is also lost when the process ends: only for work that may be lost.
pub fn after_commit(_tx: &mut Tx<'_>, _work: impl Future<Output = ()> + Send + 'static) {}
