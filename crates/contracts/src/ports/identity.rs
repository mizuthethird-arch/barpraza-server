//! The calls to identity.

use serde::{Deserialize, Serialize};
use time::OffsetDateTime;

use super::PortFuture;

/// A failed database is `Unavailable`, never an empty answer.
pub trait IdentityPort: Send + Sync {
    /// A wrong PIN, a locked one and a missing one are answers, not refusals. There is no key: a
    /// second call is a second try, and a wrong PIN counts again.
    /// `NotFound` without an active person of the venue with an open account.
    /// `Refused(validation_error)` for a PIN that is not 4 to 8 digits; it is not counted.
    fn check_pin<'a>(&'a self, staff_id: &'a str, pin: &'a str) -> PortFuture<'a, PinCheck>;

    /// Everybody of the venue by name, also who is inactive or removed.
    fn list_staff(&self) -> PortFuture<'_, Vec<StaffName>>;

    /// Active people with an open account whose role has the permission.
    /// `Refused(validation_error)` for a text that is no permission.
    fn list_people_with<'a>(&'a self, permission: &'a str) -> PortFuture<'a, Vec<StaffName>>;

    /// None for an unknown or erased account.
    fn profile_of<'a>(&'a self, customer_id: &'a str) -> PortFuture<'a, Option<CustomerProfile>>;

    /// The ids of the sessions that ended at this time or later. One that ends at the moment of the
    /// call can be missing: ask once more some seconds later.
    fn ended_sessions(&self, since: OffsetDateTime) -> PortFuture<'_, Vec<String>>;

    /// The ids of the devices that were revoked at this time or later. One that is revoked at the
    /// moment of the call can be missing: ask once more some seconds later.
    fn removed_devices(&self, since: OffsetDateTime) -> PortFuture<'_, Vec<String>>;

    /// The keys that check access tokens.
    fn public_keys(&self) -> PortFuture<'_, JwkSet>;
}

/// What came out of a PIN.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PinCheck {
    pub result: PinResult,
    /// The tries that are left after a wrong PIN.
    pub attempts_left: Option<u32>,
    /// When a locked PIN can be used again.
    #[serde(with = "time::serde::rfc3339::option")]
    pub locked_until: Option<OffsetDateTime>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PinResult {
    Ok,
    WrongPin,
    Locked,
    NoPin,
}

/// A person of the venue.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StaffName {
    pub id: String,
    pub name: String,
    pub is_active: bool,
}

/// The account of a customer.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CustomerProfile {
    pub id: String,
    pub email: String,
    pub display_name: String,
    pub phone: Option<String>,
    pub locale: String,
}

/// Public keys, as getJwks gives them.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct JwkSet {
    pub keys: Vec<Jwk>,
}

/// A public key for ES256.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Jwk {
    pub kty: String,
    pub crv: String,
    pub x: String,
    pub y: String,
    pub kid: String,
    #[serde(rename = "use")]
    pub key_use: String,
    pub alg: String,
}
