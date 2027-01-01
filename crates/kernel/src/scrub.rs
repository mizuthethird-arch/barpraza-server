//! Takes the secrets out of the texts of a log line.

mod fields;
mod named;

use std::ops::Range;

use crate::redact::REDACTED;
use fields::is_secret_key;
pub(crate) use fields::{read_json, scrub_value};
use named::named_value;

/// The secret is the part of a path after one of these, in any case.
const SECRET_PATHS: [&str; 5] = [
    "/qr/",
    "/share/",
    "/share-links/",
    "/data-exports/",
    "/rota/calendar/",
];

/// How often a part of a query is decoded before it is searched.
const DECODE_ROUNDS: usize = 3;

/// The length of the longest sign that announces a secret: `/rota/calendar/`.
const LONGEST_SIGN: usize = 15;

/// The debug text of these types holds personal data under names that no list knows.
const HIDDEN_DEBUG_TEXTS: [&str; 2] = ["EventEnvelope {", "AppError {"];

/// Takes every secret out of a text. A JSON object or list is read, and its secret fields and
/// list items are hidden. In any other text these are replaced with `[REDACTED]`: the token after
/// a secret path, the value of a secret query name or of `name: value` and `name=value`, the word
/// after `Bearer` or `Basic` and the password of a URL. All other text stays, but the debug text of
/// an `EventEnvelope` or an `AppError` is hidden whole: it holds personal data under names that no
/// list knows.
pub fn scrub(text: &str) -> String {
    match read_json(text) {
        Some(json) => scrub_value(json).to_string(),
        None => scrub_text(text),
    }
}

/// The value of a query parameter as the line shows it: decoded, or hidden.
pub(crate) fn scrub_query_value(name: &str, value: &str) -> String {
    if is_secret_query_name(name) || hides_a_secret(value.as_bytes()) {
        REDACTED.to_string()
    } else {
        percent_decoded(value)
    }
}

fn is_secret_query_name(name: &str) -> bool {
    name.to_lowercase().ends_with("token") || is_secret_key(name)
}

/// One pass over a text that is not read as JSON.
fn scrub_text(text: &str) -> String {
    if HIDDEN_DEBUG_TEXTS.iter().any(|start| text.contains(start)) {
        return REDACTED.to_string();
    }
    let bytes = text.as_bytes();
    let mut clean = String::with_capacity(text.len());
    let mut copied = 0;
    let mut at = 0;
    // A secret starts and ends beside an ASCII sign, so the text can be cut there.
    while at < bytes.len() {
        if let Some(secret) = secret_at(bytes, at) {
            clean.push_str(&text[copied..secret.start]);
            clean.push_str(REDACTED);
            copied = end_of_hidden(bytes, secret);
            at = copied;
        } else {
            at += 1;
        }
    }
    clean.push_str(&text[copied..]);
    clean
}

/// Where the hidden part ends. A value can hold a sign of its own, as in `pin: xBearer y`, and what
/// that sign announces is hidden too. Only the ends of a value are searched, so long texts stay
/// fast.
fn end_of_hidden(text: &[u8], secret: Range<usize>) -> usize {
    let mut part = secret;
    // A loop, not a function that calls itself: a long chain of values must not fill the stack.
    loop {
        let near_start = part.start..part.end.min(part.start + LONGEST_SIGN);
        let near_end = part.start.max(part.end.saturating_sub(LONGEST_SIGN))..part.end;
        let further = near_start
            .chain(near_end)
            .filter_map(|at| secret_at(text, at))
            .map(|next| next.end)
            .max();
        match further {
            Some(end) if end > part.end => part = part.end..end,
            _ => return part.end,
        }
    }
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

/// Where the secret is that the sign at `at` announces.
fn secret_at(text: &[u8], at: usize) -> Option<Range<usize>> {
    let rest = &text[at..];
    let secret = match rest[0] {
        b'/' => shifted(path_secret(rest), at),
        b'?' | b'&' | b'#' => shifted(query_secret(rest), at),
        b'b' | b'B' => shifted(scheme_secret(rest), at),
        b':' if rest.starts_with(b"://") => shifted(url_password(rest), at),
        b':' | b'=' | b',' => named_value(text, at),
        _ => None,
    };
    secret.filter(|secret| !secret.is_empty())
}

fn shifted(range: Option<Range<usize>>, by: usize) -> Option<Range<usize>> {
    range.map(|range| by + range.start..by + range.end)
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

/// The value in `?token=value`, or a part of a query that hides a secret behind `%2F`.
fn query_secret(text: &[u8]) -> Option<Range<usize>> {
    let end = 1 + length_until(&text[1..], ends_query_part);
    let Some(equals) = text[..end].iter().position(|&byte| byte == b'=') else {
        return hides_a_secret(&text[1..end]).then_some(1..end);
    };
    let start = equals + 1;
    let name = percent_decoded(&String::from_utf8_lossy(&text[1..equals]));
    if is_secret_query_name(&name) {
        let value = start + scheme_length(&text[start..]);
        let length = length_until(&text[value..], ends_query_value);
        return Some(value..value + length);
    }
    hides_a_secret(&text[start..end]).then_some(start..end)
}

/// Whether an encoded text has a secret once it is decoded.
fn hides_a_secret(encoded: &[u8]) -> bool {
    if !encoded.iter().any(|&byte| byte == b'%' || byte == b'+') {
        return false;
    }
    let mut decoded = String::from_utf8_lossy(encoded).into_owned();
    // A link inside a link is encoded twice.
    for _ in 0..DECODE_ROUNDS {
        decoded = percent_decoded(&decoded);
    }
    let bytes = decoded.as_bytes();
    // What is still encoded after that is not ordinary, so it is hidden.
    let is_still_encoded = (0..bytes.len()).any(|at| escaped_byte(&bytes[at..]).is_some());
    is_still_encoded || (0..bytes.len()).any(|at| secret_at(bytes, at).is_some())
}

/// The token in `Bearer token` or `Basic token`.
fn scheme_secret(text: &[u8]) -> Option<Range<usize>> {
    let start = scheme_length(text);
    if start == 0 {
        return None;
    }
    let length = length_until(&text[start..], ends_bearer_token);
    Some(start..start + length)
}

/// The length of `Bearer ` or `Basic ` at the start of the text, or 0.
fn scheme_length(text: &[u8]) -> usize {
    let scheme = ["bearer", "basic"]
        .iter()
        .find(|scheme| starts_with_word(text, scheme));
    let Some(scheme) = scheme else {
        return 0;
    };
    let spaces = length_until(&text[scheme.len()..], |byte| !byte.is_ascii_whitespace());
    if spaces == 0 {
        return 0;
    }
    scheme.len() + spaces
}

/// The password in `scheme://user:password@host`.
fn url_password(text: &[u8]) -> Option<Range<usize>> {
    let start = "://".len();
    // A password from a file often ends with a line break, so a line break, a tab or a form feed
    // does not end the search for the `@`.
    let ends_url = |byte| ends_path_token(byte) && !b"\n\r\t\x0c".contains(&byte);
    let end = start + length_until(&text[start..], ends_url);
    let host_sign = start + text[start..end].iter().rposition(|&byte| byte == b'@')?;
    let colon = start
        + text[start..host_sign]
            .iter()
            .position(|&byte| byte == b':')?;
    Some(colon + 1..host_sign)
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
