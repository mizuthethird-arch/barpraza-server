//! Takes the secrets out of the texts of a log line.

use std::ops::Range;

use serde_json::{Map, Value};

use crate::redact::{REDACTED, has_secret_word, is_secret_name};

/// The secret is the part of a path after one of these, in any case.
const SECRET_PATHS: [&str; 5] = [
    "/qr/",
    "/share/",
    "/share-links/",
    "/data-exports/",
    "/rota/calendar/",
];

/// The debug text of these types holds personal data under names that no list knows.
const HIDDEN_DEBUG_TEXTS: [&str; 2] = ["EventEnvelope {", "AppError {"];

/// Replaces the token after a secret path, the value of a secret query name and the word after
/// `Bearer` with `[REDACTED]`. All other text stays, but the debug text of an `EventEnvelope` or an
/// `AppError` is hidden whole: it holds personal data under names that no list knows.
pub fn scrub(text: &str) -> String {
    if HIDDEN_DEBUG_TEXTS.iter().any(|start| text.contains(start)) {
        return REDACTED.to_string();
    }
    let bytes = text.as_bytes();
    let mut clean = String::with_capacity(text.len());
    let mut copied = 0;
    let mut at = 0;
    // One pass. A secret starts and ends beside an ASCII sign, so the text can be cut there.
    while at < bytes.len() {
        if let Some(secret) = secret_at(bytes, at) {
            clean.push_str(&text[copied..secret.start]);
            clean.push_str(REDACTED);
            copied = secret.end;
            at = secret.end;
        } else {
            at += 1;
        }
    }
    clean.push_str(&text[copied..]);
    clean
}

/// Takes the secrets out of a whole log line, at any depth.
pub(crate) fn scrub_value(value: Value) -> Value {
    match value {
        Value::String(text) if might_hold_secret_fields(&text) => Value::from(REDACTED),
        Value::String(text) => Value::from(scrub(&text)),
        Value::Array(items) => Value::Array(scrub_list(items)),
        Value::Object(entries) => Value::Object(scrub_object(entries)),
        other => other,
    }
}

/// Whether a query parameter with this name holds a secret.
pub(crate) fn is_secret_query_name(name: &str) -> bool {
    name.to_lowercase().ends_with("token") || is_secret_key(name)
}

/// The text with every `%41` read as `A` and every `+` as a space, as a server reads a query.
pub(crate) fn percent_decoded(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        if let Some(byte) = escaped_byte(&bytes[at..]) {
            decoded.push(byte);
            at += 3;
        } else {
            decoded.push(if bytes[at] == b'+' { b' ' } else { bytes[at] });
            at += 1;
        }
    }
    String::from_utf8_lossy(&decoded).into_owned()
}

/// The byte of a `%41` at the start of `text`.
fn escaped_byte(text: &[u8]) -> Option<u8> {
    let [b'%', high, low, ..] = text else {
        return None;
    };
    let high = char::from(*high).to_digit(16)?;
    let low = char::from(*low).to_digit(16)?;
    u8::try_from(high * 16 + low).ok()
}

/// A name of a field or of a header. In a line `code` is secret only as the whole name.
fn is_secret_key(name: &str) -> bool {
    name.eq_ignore_ascii_case("code") || is_secret_name(name)
}

fn scrub_object(entries: Map<String, Value>) -> Map<String, Value> {
    let scrub_entry = |(key, value): (String, Value)| {
        let value = if is_secret_key(&key) && !value.is_null() {
            Value::from(REDACTED)
        } else {
            scrub_value(value)
        };
        (scrub(&key), value)
    };
    entries.into_iter().map(scrub_entry).collect()
}

/// A list of headers can be name, value, name, value: the item after a secret name is hidden.
fn scrub_list(items: Vec<Value>) -> Vec<Value> {
    let mut after_secret_name = false;
    let scrub_item = |item: Value| {
        let hide = after_secret_name;
        after_secret_name = item.as_str().is_some_and(is_secret_key);
        if hide {
            Value::from(REDACTED)
        } else {
            scrub_value(item)
        }
    };
    items.into_iter().map(scrub_item).collect()
}

/// JSON that was not read as fields, or a debug text such as `Login { password: "x" }`: no rule
/// can tell its values apart, so the text is hidden whole.
fn might_hold_secret_fields(text: &str) -> bool {
    looks_like_json(text) || (text.contains('{') && has_secret_word(text))
}

/// A text that starts like a JSON object or list, whole or cut off.
fn looks_like_json(text: &str) -> bool {
    let mut signs = text.chars().filter(|sign| !sign.is_whitespace());
    matches!(
        (signs.next(), signs.next()),
        (Some('{' | '['), Some('"' | '{' | '['))
    )
}

/// Where the secret is that the sign at `at` announces.
fn secret_at(text: &[u8], at: usize) -> Option<Range<usize>> {
    let rest = &text[at..];
    let secret = match rest[0] {
        b'/' => path_secret(rest),
        b'?' | b'&' | b'#' => query_secret(rest),
        b'b' | b'B' => bearer_secret(rest),
        _ => None,
    }?;
    (!secret.is_empty()).then(|| at + secret.start..at + secret.end)
}

/// The token in `/qr/token`.
fn path_secret(text: &[u8]) -> Option<Range<usize>> {
    let path = SECRET_PATHS
        .iter()
        .find(|path| starts_with_word(text, path))?;
    let slashes = length_until(&text[path.len()..], |byte| byte != b'/');
    let start = path.len() + slashes;
    let length = length_until(&text[start..], ends_path_token);
    Some(start..start + length)
}

/// The value in `?token=value`. Also a value that hides a secret path behind `%2F`.
fn query_secret(text: &[u8]) -> Option<Range<usize>> {
    let name_end = 1 + length_until(&text[1..], |byte| byte == b'=' || ends_query_part(byte));
    if text.get(name_end) != Some(&b'=') {
        return None;
    }
    let start = name_end + 1;
    let name = percent_decoded(&String::from_utf8_lossy(&text[1..name_end]));
    let is_secret = is_secret_query_name(&name);
    let ends_value = if is_secret {
        ends_query_value
    } else {
        ends_query_part
    };
    let end = start + length_until(&text[start..], ends_value);
    (is_secret || hides_a_secret_path(&text[start..end])).then_some(start..end)
}

fn hides_a_secret_path(value: &[u8]) -> bool {
    if !value.contains(&b'%') {
        return false;
    }
    let decoded = percent_decoded(&String::from_utf8_lossy(value));
    let decoded = decoded.as_bytes();
    (0..decoded.len()).any(|at| path_secret(&decoded[at..]).is_some())
}

/// The token in `Bearer token`.
fn bearer_secret(text: &[u8]) -> Option<Range<usize>> {
    const BEARER: &str = "bearer";
    if !starts_with_word(text, BEARER) {
        return None;
    }
    let spaces = length_until(&text[BEARER.len()..], |byte| !byte.is_ascii_whitespace());
    if spaces == 0 {
        return None;
    }
    let start = BEARER.len() + spaces;
    let length = length_until(&text[start..], ends_bearer_token);
    Some(start..start + length)
}

fn starts_with_word(text: &[u8], word: &str) -> bool {
    text.get(..word.len())
        .is_some_and(|start| start.eq_ignore_ascii_case(word.as_bytes()))
}

/// The number of bytes before the first one that ends the part.
fn length_until(text: &[u8], ends: impl Fn(u8) -> bool) -> usize {
    text.iter()
        .position(|&byte| ends(byte))
        .unwrap_or(text.len())
}

fn ends_word(byte: u8) -> bool {
    byte.is_ascii_whitespace() || byte == b'"' || byte == b'\''
}

fn ends_path_token(byte: u8) -> bool {
    ends_word(byte) || b"/?#".contains(&byte)
}

fn ends_query_value(byte: u8) -> bool {
    ends_word(byte) || b"&#".contains(&byte)
}

fn ends_query_part(byte: u8) -> bool {
    ends_query_value(byte) || byte == b'?'
}

fn ends_bearer_token(byte: u8) -> bool {
    ends_word(byte) || b",;".contains(&byte)
}
