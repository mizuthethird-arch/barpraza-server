//! Hides secrets in the details of an audit entry.

use serde_json::Value;

/// What a secret is replaced with, here and in the log lines.
pub(crate) const REDACTED: &str = "[REDACTED]";

/// A name with one of these words is secret. `code` is not here: the log lines keep `statusCode`.
const SECRET_WORDS: [&str; 16] = [
    "password",
    "passwd",
    "pwd",
    "pin",
    "token",
    "jwt",
    "otp",
    "cvv",
    "cvc",
    "apikey",
    "cookie",
    "authorization",
    "csrf",
    "identity",
    "signature",
    "secret",
];

/// Secret when these words stand together in a name, written here with `-` between them.
const SECRET_PAIRS: [&str; 3] = ["api-key", "card-number", "bp-session"];

/// Secret only as the whole name.
const SECRET_NAMES: [&str; 2] = ["x-forwarded-for", "x-real-ip"];

/// Returns a copy of `details` in which the value of every secret key is `[REDACTED]`.
pub fn redact(details: &Value) -> Value {
    match details {
        Value::Object(entries) => entries
            .iter()
            .map(|(key, value)| (key.clone(), redact_entry(key, value)))
            .collect(),
        Value::Array(items) => items.iter().map(redact).collect(),
        _ => details.clone(),
    }
}

fn redact_entry(key: &str, value: &Value) -> Value {
    // In an audit entry every name with the word `code` is secret.
    if is_secret_name(key) || words(key).iter().any(|word| word == "code") {
        Value::from(REDACTED)
    } else {
        redact(value)
    }
}

/// Whether the value under this name is a secret wherever it is written.
pub(crate) fn is_secret_name(name: &str) -> bool {
    let words = words(name);
    let has_secret_word = words
        .iter()
        .any(|word| SECRET_WORDS.contains(&word.as_str()));
    let joined = words.join("-");
    let padded = format!("-{joined}-");
    let has_secret_pair = SECRET_PAIRS
        .iter()
        .any(|pair| padded.contains(&format!("-{pair}-")));
    has_secret_word || has_secret_pair || SECRET_NAMES.contains(&joined.as_str())
}

/// The words of a name in lower case: `step2Pin`, `user.pin` and `PINCode` have the word `pin`.
/// Digits at the end of a word do not count, so `password2` is a password too.
fn words(name: &str) -> Vec<String> {
    let letters: Vec<char> = name.chars().collect();
    let mut words = vec![String::new()];
    for (at, letter) in letters.iter().enumerate() {
        if !letter.is_alphanumeric() || starts_word(&letters, at) {
            words.push(String::new());
        }
        if let Some(word) = words.last_mut().filter(|_| letter.is_alphanumeric()) {
            word.extend(letter.to_lowercase());
        }
    }
    words
        .iter()
        .map(|word| word.trim_end_matches(|end: char| end.is_ascii_digit()))
        .filter(|word| !word.is_empty())
        .map(str::to_string)
        .collect()
}

/// A change of case: the `T` of `refreshToken`, or the `C` of `PINCode`.
fn starts_word(letters: &[char], at: usize) -> bool {
    if at == 0 || !letters[at].is_uppercase() {
        return false;
    }
    let before = letters[at - 1];
    let next_is_lower = letters.get(at + 1).is_some_and(|next| next.is_lowercase());
    before.is_lowercase() || before.is_ascii_digit() || (before.is_uppercase() && next_is_lower)
}
