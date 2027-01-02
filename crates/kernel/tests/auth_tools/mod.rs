//! Keys and tokens that are made while the test runs, and a source of keys that can fail.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use jsonwebtoken::{Algorithm, EncodingKey, crypto};
use kernel::auth::{KeySource, KeysFuture, PublicKey};
use kernel::error::AppError;
use p256::SecretKey;
use p256::elliptic_curve::Generate;
use p256::elliptic_curve::sec1::ToSec1Point;
use serde_json::{Value, json};

pub const ISSUER: &str = "https://identity.test";
/// What the source says when it panics. It can hold anything, so no log may have it.
pub const PANIC_TEXT: &str = "leak-me";

/// What stands in a PKCS #8 file before the private number and before the public point.
const KEY_START: &str = "308187020100301306072a8648ce3d020106082a8648ce3d030107046d306b0201010420";
const POINT_START: &str = "a144034200";

pub struct TestKey {
    pub kid: String,
    pub private: EncodingKey,
    /// 4, x and y: what a server holds as its public key.
    pub point: Vec<u8>,
}

impl TestKey {
    pub fn new(kid: &str) -> Self {
        let secret = SecretKey::try_generate().expect("the system has random bytes");
        let point = secret.public_key().to_sec1_point(false).as_bytes().to_vec();
        let start = [from_hex(KEY_START), secret.to_bytes().to_vec()].concat();
        let der = [start, from_hex(POINT_START), point.clone()].concat();
        Self {
            kid: kid.to_string(),
            private: EncodingKey::from_ec_der(&der),
            point,
        }
    }

    pub fn public(&self) -> PublicKey {
        PublicKey {
            kid: self.kid.clone(),
            x: URL_SAFE_NO_PAD.encode(&self.point[1..33]),
            y: URL_SAFE_NO_PAD.encode(&self.point[33..]),
        }
    }

    /// A token as identity signs it.
    pub fn token(&self, claims: &Value) -> String {
        let header = json!({ "alg": "ES256", "typ": "JWT", "kid": self.kid });
        self.token_with(&header.to_string(), claims)
    }

    /// Signed with ES256, whatever the header says.
    pub fn token_with(&self, header: &str, claims: &Value) -> String {
        signed(header, claims, &self.private, Algorithm::ES256)
    }
}

pub fn from_hex(text: &str) -> Vec<u8> {
    (0..text.len())
        .step_by(2)
        .map(|start| u8::from_str_radix(&text[start..start + 2], 16).expect("two hex digits"))
        .collect()
}

pub fn signed(header: &str, claims: &Value, key: &EncodingKey, algorithm: Algorithm) -> String {
    let unsigned = unsigned(header, claims);
    let signature = crypto::sign(unsigned.as_bytes(), key, algorithm);
    format!("{unsigned}.{}", signature.expect("the key signs"))
}

/// The first two parts of a token.
pub fn unsigned(header: &str, claims: &Value) -> String {
    let [header, claims] = [header, &claims.to_string()].map(|part| URL_SAFE_NO_PAD.encode(part));
    format!("{header}.{claims}")
}

/// The seconds since 1970, moved by `seconds`.
pub fn from_now(seconds: i64) -> i64 {
    let now = SystemTime::now().duration_since(UNIX_EPOCH);
    let now = now.expect("the clock is right").as_secs();
    i64::try_from(now).expect("the clock is right") + seconds
}

pub fn staff_claims() -> Value {
    json!({
        "iss": ISSUER,
        "aud": "staff",
        "sub": "user-1",
        "venue_id": "venue-1",
        "role": "waiter",
        "permissions": ["orders.view"],
        "sid": "session-1",
        "iat": from_now(-3600),
        "exp": from_now(600),
    })
}

/// `claims` with each member of `changes`. `null` takes a claim away.
pub fn with(mut claims: Value, changes: &Value) -> Value {
    let members = claims.as_object_mut().expect("the claims are an object");
    for (name, value) in changes.as_object().expect("the changes are an object") {
        if value.is_null() {
            members.remove(name);
        } else {
            members.insert(name.clone(), value.clone());
        }
    }
    claims
}

pub fn staff_with(changes: Value) -> Value {
    with(staff_claims(), &changes)
}

#[derive(Clone, Copy)]
pub enum Mode {
    Up,
    Down,
    Hangs,
    Panics,
}

/// Counts how often it is asked. An answer takes 10 ms, so that others can ask meanwhile.
pub struct Source {
    state: Mutex<(Mode, Vec<PublicKey>)>,
    reads: AtomicUsize,
}

impl Source {
    pub fn new(keys: &[&TestKey]) -> Arc<Self> {
        Arc::new(Self {
            state: Mutex::new((Mode::Up, keys.iter().map(|key| key.public()).collect())),
            reads: AtomicUsize::new(0),
        })
    }

    pub fn set(&self, mode: Mode, keys: Vec<PublicKey>) {
        *self.state.lock().unwrap_or_else(PoisonError::into_inner) = (mode, keys);
    }

    pub fn reads(&self) -> usize {
        self.reads.load(Ordering::SeqCst)
    }
}

impl KeySource for Source {
    fn public_keys(&self) -> KeysFuture<'_> {
        Box::pin(async {
            self.reads.fetch_add(1, Ordering::SeqCst);
            let (mode, keys) = {
                let state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
                state.clone()
            };
            tokio::time::sleep(Duration::from_millis(10)).await;
            match mode {
                Mode::Up => Ok(keys),
                Mode::Down => Err(AppError::internal("identity is down".into())),
                Mode::Hangs => std::future::pending().await,
                Mode::Panics => panic!("{PANIC_TEXT}"),
            }
        })
    }
}

/// Every fault of a table, so that one red row does not hide the next one.
pub fn assert_no_faults(faults: &[String]) {
    assert!(faults.is_empty(), "\n{}", faults.join("\n"));
}
