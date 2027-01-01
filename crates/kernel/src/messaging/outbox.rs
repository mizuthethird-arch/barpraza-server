//! Writes an event into the outbox of a module, with the change that it tells about.

use serde::Serialize;

use crate::db::Tx;
use crate::error::AppError;

/// Writes the events of one module.
#[derive(Clone)]
pub struct Outbox;

/// `producer` is the name of the module that the events come from, for example `venue`.
pub fn create_outbox(_producer: &str, _venue_id: &str) -> Outbox {
    Outbox
}

impl Outbox {
    /// Checks the event against its contract and saves it in the transaction of the caller.
    /// Returns the id of the event.
    pub async fn enqueue(
        &self,
        _tx: &mut Tx<'_>,
        _event_type: &str,
        _data: &(impl Serialize + Sync),
    ) -> Result<String, AppError> {
        Err(AppError::internal("enqueue is not built".into()))
    }
}
