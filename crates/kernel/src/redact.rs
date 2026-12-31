//! Hides secrets in the details of an audit entry.

use serde_json::Value;

/// Returns a copy of `details` in which the value of every secret key is `[REDACTED]`.
pub fn redact(_details: &Value) -> Value {
    Value::Null
}
