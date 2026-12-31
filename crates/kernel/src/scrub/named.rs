//! The value after a secret name, in a text that is not read as JSON.

use std::ops::Range;

use super::fields::is_exact_secret_name;
use super::{ends_word, length_until, scheme_length};
use crate::redact::{REDACTED, is_secret_name};

/// The value in `password: value`, `"pin":"value"`, `token=value` or `["x-api-key","value"`.
pub(super) fn named_value(text: &[u8], at: usize) -> Option<Range<usize>> {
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
///
/// In `user password: x` the sign is the `:` and the name is `password`.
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
///
/// In `\"a\\\"b\"`, the debug text of `"a\"b"`, the value is `a\\\"b`.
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

fn ends_plain_value(byte: u8) -> bool {
    ends_word(byte) || b",;&)}]({[".contains(&byte)
}
