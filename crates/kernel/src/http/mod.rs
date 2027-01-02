pub mod deadlock;
pub mod guards;
pub mod idempotency;
pub mod json_body;
mod rate_limit;
pub mod run_to_end;
pub mod service;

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
