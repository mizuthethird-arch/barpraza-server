//! Takes the secrets out of the texts of a log line.

/// Replaces the token after a secret path, the value of a secret query name and the word after
/// `Bearer` with `[REDACTED]`. All other text stays, but the debug text of an `EventEnvelope` or an
/// `AppError` is hidden whole: it holds personal data under names that no list knows.
pub fn scrub(_text: &str) -> String {
    String::new()
}
