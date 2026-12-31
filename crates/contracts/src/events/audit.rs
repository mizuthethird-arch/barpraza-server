//! The data of audit.entry, which every module publishes.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AuditEntry {
    pub actor_kind: Option<String>,
    pub actor_id: Option<String>,
    pub action: String,
    pub entity: Option<String>,
    pub entity_id: Option<String>,
    pub data: BTreeMap<String, String>,
    pub ip_hash: Option<String>,
    pub request_id: Option<String>,
}
