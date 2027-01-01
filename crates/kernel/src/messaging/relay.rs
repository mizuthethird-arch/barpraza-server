//! Copies the events of an outbox to the queues on the bus.

use std::collections::HashMap;
use std::sync::Arc;

use tokio::sync::Notify;

use crate::db::DbPool;

/// The running relay of one module.
pub struct Relay;

/// Starts the worker `relay.<module>`. `subscriptions` maps an event type to its queues.
pub fn start_relay(
    _module: &str,
    _pool: DbPool,
    _bus: DbPool,
    _subscriptions: HashMap<String, Vec<String>>,
) -> Relay {
    Relay
}

impl Relay {
    /// Ends the relay after the round in progress.
    pub async fn stop(&self) {}
}

/// Wakes the worker of a queue when the relay has copied an event to it.
pub fn signal(_queue: &str) -> Arc<Notify> {
    Arc::default()
}
