pub mod deadlock;
pub mod guards;
pub mod idempotency;
pub mod json_body;
mod rate_limit;
pub mod run_to_end;
pub mod service;

use sha2::{Digest, Sha256};

pub use guards::csrf::{CsrfOptions, csrf};
pub use guards::pin_guard::pin_guard;
pub use guards::read_cookie::read_cookie;
pub use guards::refuse::refuse;
pub use json_body::{JsonBody, raw_body};
pub use rate_limit::{rate_limit, rate_limit_failures};
pub use run_to_end::RunningRequests;
pub use service::{ServiceOptions, client_ip, create_service};

/// The parts of a rate limit beside the two functions that make one.
pub mod limits {
    pub use super::rate_limit::{
        Hit, LimitKey, LimitStore, MemoryStore, MySqlStore, RateLimit, by_address, by_body_field,
        by_header, limit_key,
    };
}

/// The SHA-256 of the parts, as 64 hex characters. Each part has its length in front: otherwise
/// `ab` and `c` would give the hash of `a` and `bc`.
fn hash_of(parts: &[&[u8]]) -> String {
    let mut hash = Sha256::new();
    for part in parts {
        hash.update(part.len().to_be_bytes());
        hash.update(part);
    }
    let bytes = hash.finalize();
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}
