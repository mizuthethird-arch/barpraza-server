//! What a rule counts by, and the key that the store gets for it.

use std::net::IpAddr;
use std::sync::Arc;

use axum::extract::Request;
use serde_json::Value;

use crate::http::hash_of;
use crate::http::json_body::raw_body;
use crate::http::service::client_ip;

type ValueOf = Arc<dyn Fn(&Request) -> Option<Vec<u8>> + Send + Sync>;

/// What a rule counts by. Two rules with the same name and the same store share their counts.
#[derive(Clone)]
pub struct LimitKey {
    name: String,
    value: ValueOf,
}

impl LimitKey {
    /// `value` gives None when the rule does not count this request.
    pub fn new(
        name: impl Into<String>,
        value: impl Fn(&Request) -> Option<String> + Send + Sync + 'static,
    ) -> Self {
        Self::by_bytes(name, move |request| value(request).map(String::into_bytes))
    }

    fn by_bytes(
        name: impl Into<String>,
        value: impl Fn(&Request) -> Option<Vec<u8>> + Send + Sync + 'static,
    ) -> Self {
        Self {
            name: name.into(),
            value: Arc::new(value),
        }
    }

    /// The key in the store. None when the rule does not count this request.
    pub(super) fn of(&self, request: &Request) -> Option<String> {
        let value = (self.value)(request)?;
        Some(hashed(&self.name, &value))
    }
}

/// Counts by the address of the caller, an IPv6 address by its /64: one home has all of it.
/// Requests without an address count together, so that the limit is never open.
pub fn by_address(name: impl Into<String>) -> LimitKey {
    LimitKey::new(name, |request| {
        let address = client_ip(request.extensions());
        Some(address.map_or("no address".to_string(), network_of))
    })
}

/// `client_ip` gives IPv4 inside of IPv6 as IPv4 already.
fn network_of(address: IpAddr) -> String {
    match address {
        IpAddr::V4(address) => address.to_string(),
        IpAddr::V6(address) => {
            let [a, b, c, d, ..] = address.segments();
            format!("{a:x}:{b:x}:{c:x}:{d:x}::/64")
        }
    }
}

/// Counts by a text in the JSON body, trimmed and in lower case. Without a JSON body, without the
/// field, or when the field is no text, the rule does not count the request.
///
/// A body that is a list does count: serde reads a struct from a list too, by the order of its
/// fields, so the route could get a value that this rule does not find. All lists of one rule share
/// one count, whoever sends them. So a route behind it takes an object and not a list.
pub fn by_body_field(name: impl Into<String>, field: impl Into<String>) -> LimitKey {
    let field = field.into();
    LimitKey::new(name, move |request| {
        let body: Value = serde_json::from_str(raw_body(request.extensions())).ok()?;
        if body.is_array() {
            // In capitals, so no text of a field is the same: those are in lower case.
            return Some("LIST".to_string());
        }
        let text = body.get(&field)?.as_str()?;
        Some(text.trim().to_lowercase())
    })
}

/// Counts by the bytes of a header: one that is no text does not switch the rule off. Without the
/// header the rule does not count the request.
pub fn by_header(name: impl Into<String>, header: impl Into<String>) -> LimitKey {
    let header = header.into();
    LimitKey::by_bytes(name, move |request| {
        let value = request.headers().get(&header)?;
        Some(value.as_bytes().to_vec())
    })
}

/// The key in the store, for a module that counts by hand: 64 hex characters. `value` counts as it
/// is, so a text of a body field comes trimmed and in lower case.
pub fn limit_key(name: &str, value: &str) -> String {
    hashed(name, value.as_bytes())
}

/// A hash, so that no address and no e-mail reaches the store.
fn hashed(name: &str, value: &[u8]) -> String {
    hash_of(&[name.as_bytes(), value])
}
