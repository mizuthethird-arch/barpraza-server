//! The data of the events that identity publishes.
//! A field that the contract requires but that may be null is written as null.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StaffInvited {
    pub staff_id: String,
    pub venue_id: String,
    pub email: String,
    pub expires_at: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StaffSignedIn {
    pub staff_id: String,
    pub device_id: Option<String>,
    pub method: String,
    pub surface: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DeviceRevoked {
    pub device_id: Option<String>,
    pub venue_id: String,
    pub revoked_by: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CustomerRegistered {
    pub user_id: String,
    pub venue_id: String,
    pub email: String,
    /// A JSON list as text, such as `["privacy"]`.
    pub consents: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PermissionsChanged {
    pub role_id: String,
    /// The keys joined with commas, such as `orders.cancel,orders.view`.
    pub permission_keys: String,
}
