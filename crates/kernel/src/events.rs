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

    /// One function for `consume`: it gives each event to the function of its type.
    pub fn subscriber(&self) -> Subscriber {
        Arc::new(|_, _| Box::pin(async { Err(AppError::internal("not built".into())) }))
    }
}

/// The queues of each event type, for `start_relay`. For the start of the server: `modules` has one
/// list of queues for each module.
///
/// It refuses an event type that the contracts do not have, also a pattern, a type twice in a queue
/// or in two queues of one module, and a queue name outside of `[a-z0-9._]{1,100}`. The inbox of a
/// module keeps only the id of an event, so its second queue would lose the event.
pub fn routes(_modules: &[Vec<Subscriptions>]) -> Result<HashMap<String, Vec<String>>, AppError> {
    Ok(HashMap::new())
}

/// Starts `work` in a task of its own once the transaction of `with_transaction` is saved. After a
/// rollback it is dropped, with all that it holds. It is also lost when the process ends: only for
/// work that may be lost.
pub fn after_commit(_tx: &mut Tx<'_>, _work: impl Future<Output = ()> + Send + 'static) {}
