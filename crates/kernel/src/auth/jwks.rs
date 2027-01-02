//! Checks the signature and the times of a token.

use std::pin::Pin;
use std::sync::Arc;

use serde_json::{Map, Value};

use crate::error::AppError;

/// What a token says. Its signature, issuer, audience and times are checked; the type of every
/// other claim is not.
pub type Claims = Map<String, Value>;

/// Whom a token is made for. A list and no text, so that nobody can ask for a misspelt one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Audience {
    /// `staff`
    Staff,
    /// `customer`
    Customer,
    /// `pin-confirmation`
    PinConfirmation,
}

/// A public ES256 key. `x` and `y` are the members of its JWK: base64url of 32 bytes each.
#[derive(Clone, Debug)]
pub struct PublicKey {
    pub kid: String,
    pub x: String,
    pub y: String,
}

/// A trait with `async fn` does not work behind `Arc<dyn ...>`.
pub type KeysFuture<'a> =
    Pin<Box<dyn Future<Output = Result<Vec<PublicKey>, AppError>> + Send + 'a>>;

/// Gives the public keys that are valid now. Identity has one, a test has its own.
pub trait KeySource: Send + Sync {
    fn public_keys(&self) -> KeysFuture<'_>;
}

/// Shared by the guards, the gateway and the PIN guard, so that the keys are read once for all.
pub struct TokenVerifier {}

impl TokenVerifier {
    /// The clock skew is 30 s.
    pub fn new(issuer: &str, keys: Arc<dyn KeySource>) -> Self {
        let _ = (issuer, keys);
        Self {}
    }

    /// The seconds that `exp` and `nbf` may be wrong.
    pub fn clock_skew(self, seconds: u64) -> Self {
        let _ = seconds;
        self
    }

    /// Every failure is 401 `session_expired`. The log line `token refused` has the `reason`, never
    /// the token.
    pub async fn verify(&self, token: &str, audience: Audience) -> Result<Claims, AppError> {
        let _ = (token, audience);
        Err(AppError::internal(
            "the token check is not built yet".into(),
        ))
    }
}
