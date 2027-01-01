//! The secrets of fields and lists: a JSON object or list, and the fields of a log line.

use serde_json::{Map, Value};

use super::scrub_text;
use crate::redact::{REDACTED, is_secret_name};

/// The text as a JSON object or list, if it is one.
pub(crate) fn read_json(text: &str) -> Option<Value> {
    serde_json::from_str::<Value>(text)
        .ok()
        .filter(|json| json.is_object() || json.is_array())
}

/// Takes the secrets out of fields and lists, at any depth.
pub(crate) fn scrub_value(value: Value) -> Value {
    match value {
        // A text inside is not read as JSON again, so a text can never make this go deeper.
        Value::String(text) => Value::from(scrub_text(&text)),
        Value::Array(items) => Value::Array(scrub_list(items)),
        Value::Object(entries) => Value::Object(scrub_object(entries)),
        other => other,
    }
}

/// A name of a field or of a header. In a line `code` is secret only as the whole name.
pub(super) fn is_secret_key(name: &str) -> bool {
    name.eq_ignore_ascii_case("code") || is_secret_name(name)
}

fn scrub_object(entries: Map<String, Value>) -> Map<String, Value> {
    let names_a_secret = holds_a_secret_name(&entries);
    let scrub_entry = |(key, value): (String, Value)| {
        let is_secret =
            is_secret_key(&key) || (names_a_secret && key.eq_ignore_ascii_case("value"));
        let value = if is_secret && !value.is_null() {
            Value::from(REDACTED)
        } else {
            scrub_value(value)
        };
        (scrub_text(&key), value)
    };
    entries.into_iter().map(scrub_entry).collect()
}

/// As in `{"name": "password", "value": "x"}`.
fn holds_a_secret_name(entries: &Map<String, Value>) -> bool {
    entries.iter().any(|(key, value)| {
        key.eq_ignore_ascii_case("name") && value.as_str().is_some_and(is_exact_secret_name)
    })
}

/// A list of headers can be name, value, name, value: the item after a secret name is hidden.
fn scrub_list(items: Vec<Value>) -> Vec<Value> {
    let mut after_secret_name = false;
    let scrub_item = |item: Value| {
        let hide = after_secret_name;
        after_secret_name = item.as_str().is_some_and(is_exact_secret_name);
        if hide {
            Value::from(REDACTED)
        } else {
            scrub_value(item)
        }
    };
    items.into_iter().map(scrub_item).collect()
}

/// A name and nothing else: `x-api-key`, but not `invalid token` or `pin.changed`.
pub(super) fn is_exact_secret_name(text: &str) -> bool {
    let is_name = |sign: char| sign.is_alphanumeric() || sign == '-' || sign == '_';
    text.chars().all(is_name) && is_secret_key(text)
}
