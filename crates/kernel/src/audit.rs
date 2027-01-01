//! Writes who did what, as an event in the transaction of the change.

use std::collections::BTreeMap;

use crate::db::Tx;
use crate::error::AppError;
use crate::messaging::outbox::Outbox;

/// One entry of the audit log. Only `action` must be there.
#[derive(Clone, Debug, Default)]
pub struct AuditEntry {
    pub actor_kind: Option<String>,
    pub actor_id: Option<String>,
    /// What happened, for example `venue.pause`.
    pub action: String,
    pub entity: Option<String>,
    pub entity_id: Option<String>,
    /// Details. The values of secret names are replaced before the entry is saved.
    pub data: BTreeMap<String, String>,
    pub ip_hash: Option<String>,
    pub request_id: Option<String>,
}

/// Writes the audit entries of one module.
#[derive(Clone)]
pub struct Audit;

pub fn create_audit(_outbox: Outbox) -> Audit {
    Audit
}

impl Audit {
    /// Saves the entry as the event `audit.entry`. Returns the id of the event.
    pub async fn write(&self, _tx: &mut Tx<'_>, _entry: AuditEntry) -> Result<String, AppError> {
        Err(AppError::internal("write is not built".into()))
    }
}
