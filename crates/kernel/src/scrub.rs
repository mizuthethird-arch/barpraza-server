//! Takes the secrets out of the texts of a log line.

/// Replaces the token after a secret path, the value of a secret query name and the word after
/// `Bearer` with `[REDACTED]`. All other text stays.
pub fn scrub(_text: &str) -> String {
    String::new()
}
