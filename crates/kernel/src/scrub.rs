//! Takes the secrets out of the texts of a log line.

use std::ops::Range;

use serde_json::{Map, Value};

use crate::redact::{REDACTED, is_secret_name};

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
            copied = secret.end;
            at = secret.end;
        } else {
            at += 1;
        }
    }
    clean.push_str(&text[copied..]);
    clean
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
fn is_exact_secret_name(text: &str) -> bool {
    let is_name = |sign: char| sign.is_alphanumeric() || sign == '-' || sign == '_';
    text.chars().all(is_name) && is_secret_key(text)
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
    let end = start + length_until(&text[start..], ends_path_token);
    let host_sign = start + text[start..end].iter().rposition(|&byte| byte == b'@')?;
    let colon = start
        + text[start..host_sign]
            .iter()
            .position(|&byte| byte == b':')?;
    Some(colon + 1..host_sign)
}

/// The value in `password: value`, `"pin":"value"`, `token=value` or `["x-api-key","value"`.
fn named_value(text: &[u8], at: usize) -> Option<Range<usize>> {
    let name = secret_name_before(text, at)?;
    if text[at] == b':' && is_port(text, at) {
        return None;
    }
    let mut start = at + 1;
    if text[at..].starts_with(b"=>") {
        start += 1;
    }
    start += gap_length(&text[start..]);
    start += scheme_length(&text[start..]);
    // The debug text of bytes puts a `b` before the quote.
    if matches!(text.get(start..start + 2), Some([b'b', b'"' | b'\\'])) {
        start += 1;
    }
    let escapes = length_until(&text[start..], |byte| byte != b'\\');
    let is_code = name.eq_ignore_ascii_case("code");
    match text.get(start + escapes) {
        Some(&quote @ (b'"' | b'\'')) => {
            let value = quoted_value(text, start + escapes + 1, quote, escapes);
            (!is_code || is_one_time_code(&text[value.clone()])).then_some(value)
        }
        // A code without quotes tells what went wrong.
        _ if is_code => None,
        _ if text[start..].starts_with(REDACTED.as_bytes()) => None,
        _ if is_value_of_many_parts(name) => {
            let length = length_until(&text[start..], |byte| byte == b'\n');
            Some(start..start + length)
        }
        _ => Some(plain_value(text, start)),
    }
}

/// The name before the sign at `at`, if its value can be secret. A `,` only counts after a name
/// that opens a list or a pair, as in `["pin",` and `("pin",`.
fn secret_name_before(text: &[u8], at: usize) -> Option<&str> {
    let is_quote = |byte: &u8| matches!(byte, b'"' | b'\'' | b'\\');
    let spaced = text[..at].trim_ascii_end();
    let end = spaced.len()
        - spaced
            .iter()
            .rev()
            .take_while(|byte| is_quote(byte))
            .count();
    let start = name_start(&text[..end]);
    let name = std::str::from_utf8(&text[start..end]).ok()?;
    if name.is_empty() {
        return None;
    }
    if text[at] == b',' {
        let before = &text[..start];
        let quotes = before
            .iter()
            .rev()
            .take_while(|byte| is_quote(byte))
            .count();
        let opening = &before[..before.len() - quotes];
        let opens = quotes > 0 && (opening.ends_with(b"[") || opening.ends_with(b"("));
        return (opens && is_exact_secret_name(name)).then_some(name);
    }
    if name.eq_ignore_ascii_case("value") {
        return secret_name_of_the_pair(&text[..start]);
    }
    if is_secret_name(name) || name.eq_ignore_ascii_case("code") {
        return Some(name);
    }
    name_of_two_words(text, start, end)
}

/// The secret name in `name: "password", ` before a `value`.
fn secret_name_of_the_pair(before: &[u8]) -> Option<&str> {
    let before = without_quotes_and_spaces(before).strip_suffix(b",")?;
    let (before, given) = split_last_name(without_quotes_and_spaces(before));
    let before = without_quotes_and_spaces(before);
    let before = before
        .strip_suffix(b":")
        .or_else(|| before.strip_suffix(b"="))?;
    let (_, label) = split_last_name(without_quotes_and_spaces(before));
    let given = std::str::from_utf8(given).ok()?;
    (label.eq_ignore_ascii_case(b"name") && is_exact_secret_name(given)).then_some(given)
}

fn without_quotes_and_spaces(text: &[u8]) -> &[u8] {
    let is_filler = |byte: &&u8| byte.is_ascii_whitespace() || b"\"'\\".contains(byte);
    &text[..text.len() - text.iter().rev().take_while(is_filler).count()]
}

fn split_last_name(text: &[u8]) -> (&[u8], &[u8]) {
    text.split_at(name_start(text))
}

/// `card number` and `api key`, written with a space.
fn name_of_two_words(text: &[u8], start: usize, end: usize) -> Option<&str> {
    let second = &text[start..end];
    if !(second.eq_ignore_ascii_case(b"number") || second.eq_ignore_ascii_case(b"key")) {
        return None;
    }
    let first = name_start(text[..start].strip_suffix(b" ")?);
    let name = std::str::from_utf8(&text[first..end]).ok()?;
    is_secret_name(name).then_some(name)
}

/// The `:3000` of `http://identity:3000` is a port, although the host has the name of a secret.
fn is_port(text: &[u8], colon: usize) -> bool {
    let digits = length_until(&text[colon + 1..], |byte| !byte.is_ascii_digit());
    let goes_on = text
        .get(colon + 1 + digits)
        .is_some_and(|byte| byte.is_ascii_alphanumeric() || b"-_@".contains(byte));
    let is_host = text[..name_start(&text[..colon])].ends_with(b"://");
    is_host && (1..=5).contains(&digits) && !goes_on
}

/// The white space between a sign and its value, also as a debug text writes it: `\n`, `\t`.
fn gap_length(text: &[u8]) -> usize {
    let mut length = 0;
    loop {
        if text.get(length).is_some_and(u8::is_ascii_whitespace) {
            length += 1;
        } else if matches!(
            text.get(length..length + 2),
            Some([b'\\', b'n' | b'r' | b't'])
        ) {
            length += 2;
        } else {
            return length;
        }
    }
}

fn is_one_time_code(value: &[u8]) -> bool {
    (4..=10).contains(&value.len()) && value.iter().all(u8::is_ascii_digit)
}

/// Where the name begins that ends the text.
fn name_start(text: &[u8]) -> usize {
    let is_name = |byte: &&u8| byte.is_ascii_alphanumeric() || b"_-.".contains(byte);
    text.len() - text.iter().rev().take_while(is_name).count()
}

/// The text up to the quote that closes it. A quote with more `\` before it is part of the value.
fn quoted_value(text: &[u8], start: usize, quote: u8, escapes: usize) -> Range<usize> {
    let mut backslashes = 0;
    for (at, &byte) in text.iter().enumerate().skip(start) {
        if byte == quote && backslashes <= escapes {
            return start..at - backslashes;
        }
        backslashes = if byte == b'\\' { backslashes + 1 } else { 0 };
    }
    start..text.len()
}

/// A value without quotes. When it opens a structure, as in `Some(..)` or `Token { .. }`, all the
/// rest is hidden.
fn plain_value(text: &[u8], start: usize) -> Range<usize> {
    let end = start + length_until(&text[start..], ends_plain_value);
    let next = text[end..].trim_ascii_start().first();
    if matches!(next, Some(b'(' | b'{' | b'[')) {
        return start..text.len();
    }
    start..end
}

/// Cookies, addresses and the groups of a card number go on to the end of the line.
fn is_value_of_many_parts(name: &str) -> bool {
    let letters: String = name
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .map(|letter| letter.to_ascii_lowercase())
        .collect();
    [
        "cookie",
        "authorization",
        "xforwardedfor",
        "xrealip",
        "cardnumber",
    ]
    .iter()
    .any(|end| letters.ends_with(end))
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

fn ends_plain_value(byte: u8) -> bool {
    ends_word(byte) || b",;&)}]({[".contains(&byte)
}
