//! Checks the signature and the times of a token.

use std::collections::HashMap;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use jsonwebtoken::errors::ErrorKind;
use jsonwebtoken::{Algorithm, DecodingKey, Validation, decode, decode_header};
use serde_json::{Map, Value};
use tokio::sync::watch;
use tokio::time::{Instant, timeout};

use crate::error::{AppError, ErrorCode};
use crate::workers::{guarded, lock};

const DEFAULT_CLOCK_SKEW_SECONDS: u64 = 30;
/// How long the keys are used before they are read again.
const KEYS_MAX_AGE: Duration = Duration::from_secs(600);
const READ_LIMIT: Duration = Duration::from_secs(5);
/// From the end of a read to the start of the next one.
const PAUSE_WITH_KEYS: Duration = Duration::from_secs(30);
/// Short, because nobody can sign in meanwhile.
const PAUSE_WITHOUT_KEYS: Duration = Duration::from_secs(1);
/// 32 bytes as base64url.
const COORDINATE_LENGTH: usize = 43;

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

impl Audience {
    fn as_str(self) -> &'static str {
        match self {
            Self::Staff => "staff",
            Self::Customer => "customer",
            Self::PinConfirmation => "pin-confirmation",
        }
    }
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
pub struct TokenVerifier {
    issuer: String,
    clock_skew: u64,
    keys: Arc<SharedKeys>,
}

impl TokenVerifier {
    /// The clock skew is 30 s.
    pub fn new(issuer: &str, keys: Arc<dyn KeySource>) -> Self {
        Self {
            issuer: issuer.to_string(),
            clock_skew: DEFAULT_CLOCK_SKEW_SECONDS,
            keys: Arc::new(SharedKeys {
                source: keys,
                state: Mutex::default(),
            }),
        }
    }

    /// The seconds that `exp` and `nbf` may be wrong.
    pub fn clock_skew(mut self, seconds: u64) -> Self {
        self.clock_skew = seconds;
        self
    }

    /// Every failure is 401 `session_expired`. The log line `token refused` has the `reason`, never
    /// the token. The reason is one of these words, and never a text of the library or of the token:
    /// `malformed`, `algorithm`, `unknown_kid`, `no_keys`, `signature`, `expired`, `not_yet_valid`,
    /// `issuer`, `audience`, `claims`. `Auth` writes the same line, with `claims` for a claim that an
    /// identity needs, and with `session_ended`.
    /// An `alg` that the library does not know is `malformed`, another one that it knows `algorithm`.
    ///
    /// The keys are kept for 10 minutes. A read of the keys has 5 s and does not end with its caller. A
    /// token whose key is known and not older than that never waits for one. Between two reads are
    /// 30 s, but only 1 s as long as there are no keys. A list without a usable key is a failed read,
    /// and a failed read leaves the old keys in use.
    pub async fn verify(&self, token: &str, audience: Audience) -> Result<Claims, AppError> {
        self.check(token, audience).await.map_err(token_refused)
    }

    /// The error is the `reason` for the log.
    async fn check(&self, token: &str, audience: Audience) -> Result<Claims, &'static str> {
        let header = decode_header(token).map_err(|_| "malformed")?;
        if header.alg != Algorithm::ES256 {
            return Err("algorithm");
        }
        let kid = header.kid.ok_or("malformed")?;
        let key = self.keys.find(&kid).await?;

        let token = decode::<Claims>(token, &key, &self.validation(audience));
        let claims = token.map_err(|error| reason_of(error.kind()))?.claims;
        // The library also takes a list that holds our issuer.
        if claims.get("iss").and_then(Value::as_str) != Some(&self.issuer) {
            return Err("issuer");
        }
        Ok(claims)
    }

    /// By itself the library checks no `nbf`, and lets a token without `iss` or `aud` pass.
    fn validation(&self, audience: Audience) -> Validation {
        let mut validation = Validation::new(Algorithm::ES256);
        validation.leeway = self.clock_skew;
        validation.validate_nbf = true;
        validation.set_required_spec_claims(&["exp", "iss", "aud"]);
        validation.set_issuer(&[&self.issuer]);
        validation.set_audience(&[audience.as_str()]);
        validation
    }
}

/// Logs why a token is refused and gives the answer for it. `reason` is a word of the list at
/// `TokenVerifier::verify`.
pub(super) fn token_refused(reason: &'static str) -> AppError {
    tracing::info!(reason, "token refused");
    session_expired()
}

pub(super) fn session_expired() -> AppError {
    AppError::new(ErrorCode::SessionExpired, "Session expired")
}

fn reason_of(error: &ErrorKind) -> &'static str {
    match error {
        ErrorKind::InvalidSignature => "signature",
        ErrorKind::ExpiredSignature => "expired",
        ErrorKind::ImmatureSignature => "not_yet_valid",
        ErrorKind::InvalidIssuer => "issuer",
        ErrorKind::InvalidAudience => "audience",
        ErrorKind::MissingRequiredClaim(_) | ErrorKind::InvalidClaimFormat(_) => "claims",
        _ => "malformed",
    }
}

/// The keys of the source, read once for all callers.
struct SharedKeys {
    source: Arc<dyn KeySource>,
    state: Mutex<KeyState>,
}

#[derive(Default)]
struct KeyState {
    by_kid: HashMap<String, DecodingKey>,
    /// When the keys in `by_kid` came.
    keys_since: Option<Instant>,
    /// When the last read ended, also a failed one.
    last_read: Option<Instant>,
    /// The newest read. Its task holds the sender, so the channel is closed as soon as the read has
    /// ended, in whatever way.
    read: Option<watch::Receiver<()>>,
}

impl KeyState {
    fn is_fresh(&self) -> bool {
        self.keys_since
            .is_some_and(|since| since.elapsed() < KEYS_MAX_AGE)
    }

    fn running_read(&self) -> Option<watch::Receiver<()>> {
        let read = self.read.as_ref()?;
        let is_running = read.has_changed().is_ok();
        is_running.then(|| read.clone())
    }

    fn may_read(&self) -> bool {
        let pause = if self.by_kid.is_empty() {
            PAUSE_WITHOUT_KEYS
        } else {
            PAUSE_WITH_KEYS
        };
        self.last_read.is_none_or(|end| end.elapsed() >= pause)
    }
}

impl SharedKeys {
    /// Waits for a read only when the key is unknown or too old. The error is the `reason` for the
    /// log.
    async fn find(self: &Arc<Self>, kid: &str) -> Result<DecodingKey, &'static str> {
        let read = {
            let mut state = lock(&self.state);
            if state.is_fresh()
                && let Some(key) = state.by_kid.get(kid)
            {
                return Ok(key.clone());
            }
            self.running_or_new_read(&mut state)
        };
        if let Some(mut read) = read {
            // Nothing is ever sent: this returns when the read has ended.
            let _ = read.changed().await;
        }

        let state = lock(&self.state);
        match state.by_kid.get(kid) {
            Some(key) => Ok(key.clone()),
            None if state.by_kid.is_empty() => Err("no_keys"),
            None => Err("unknown_kid"),
        }
    }

    /// None when the last read was a moment ago.
    fn running_or_new_read(self: &Arc<Self>, state: &mut KeyState) -> Option<watch::Receiver<()>> {
        if let Some(read) = state.running_read() {
            return Some(read);
        }
        if !state.may_read() {
            return None;
        }
        let (running, read) = watch::channel(());
        state.read = Some(read.clone());
        // A task of its own, so that the read does not end with the caller that began it.
        tokio::spawn(self.clone().read(running));
        Some(read)
    }

    /// Holds `_running` until the new keys are in place.
    async fn read(self: Arc<Self>, _running: watch::Sender<()>) {
        let keys = usable_keys(self.source.clone()).await;
        if let Err(cause) = &keys {
            tracing::warn!(?cause, "public keys not read");
        }

        let mut state = lock(&self.state);
        state.last_read = Some(Instant::now());
        if let Ok(keys) = keys {
            state.by_kid = keys;
            state.keys_since = state.last_read;
        }
    }
}

/// The error is the cause for the log.
async fn usable_keys(source: Arc<dyn KeySource>) -> Result<HashMap<String, DecodingKey>, String> {
    let read = guarded(async move { source.public_keys().await });
    let keys = timeout(READ_LIMIT, read)
        .await
        .map_err(|_| "no answer in time".to_string())?
        .map_err(|error| error.cause_text())?;

    let keys: HashMap<_, _> = keys.into_iter().filter_map(decoding_key).collect();
    if keys.is_empty() {
        return Err("no usable key".to_string());
    }
    Ok(keys)
}

/// None for a key that nobody can use. The library takes a coordinate of any length.
fn decoding_key(key: PublicKey) -> Option<(String, DecodingKey)> {
    if key.x.len() != COORDINATE_LENGTH || key.y.len() != COORDINATE_LENGTH {
        return None;
    }
    let decoded = DecodingKey::from_ec_components(&key.x, &key.y).ok()?;
    Some((key.kid, decoded))
}
