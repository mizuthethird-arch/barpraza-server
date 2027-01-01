//! Writes who did what, as an event in the transaction of the change.

use std::collections::BTreeMap;
use std::fmt;

use serde_json::json;

use crate::db::Tx;
use crate::error::AppError;
use crate::messaging::outbox::Outbox;
use crate::redact::redact;

/// One entry of the audit log. Only `action` must be there.
#[derive(Clone, Default)]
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

/// Without the fields that can name or describe a person.
impl fmt::Debug for AuditEntry {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("AuditEntry")
            .field("action", &self.action)
            .field("entity", &self.entity)
            .finish_non_exhaustive()
    }
}

/// Writes the audit entries of one module.
#[derive(Clone)]
pub struct Audit {
    outbox: Outbox,
}

pub fn create_audit(outbox: Outbox) -> Audit {
    Audit { outbox }
}

impl Audit {
    /// Saves the entry as the event `audit.entry`. Returns the id of the event.
    pub async fn write(&self, tx: &mut Tx<'_>, entry: AuditEntry) -> Result<String, AppError> {
        if entry.action.is_empty() {
            return Err(AppError::internal("An audit entry needs an action".into()));
        }
        let data = json!({
            "actor_kind": entry.actor_kind,
            "actor_id": entry.actor_id,
            "action": entry.action,
            "entity": entry.entity,
            "entity_id": entry.entity_id,
            "data": redact(&json!(entry.data)),
            "ip_hash": entry.ip_hash,
            "request_id": entry.request_id,
        });
        self.outbox.enqueue(tx, "audit.entry", &data).await
    }
}
