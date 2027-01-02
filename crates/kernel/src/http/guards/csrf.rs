use axum::http::HeaderMap;
use sha2::{Digest, Sha256};

use super::read_cookie::read_cookie;
use super::single_header;
use crate::error::{AppError, ErrorCode};

/// Both come from the settings of the server, so a module cannot take the cookie of another
/// environment by mistake.
#[derive(Clone, Debug)]
pub struct CsrfOptions {
    /// For example `https://admin.example.com`. Compared as a whole and with its capitals.
    pub allowed_origins: Vec<String>,
    /// The name of the cookie.
    pub cookie: &'static str,
}

impl CsrfOptions {
    /// The cookie is `bp_csrf`, with `__Host-` when NODE_ENV is `production`.
    pub fn for_env(allowed_origins: Vec<String>, node_env: &str) -> Self {
        let cookie = if node_env == "production" {
            "__Host-bp_csrf"
        } else {
            "bp_csrf"
        };
        Self {
            allowed_origins,
            cookie,
        }
    }
}

/// Refuses with 403 `csrf`, unless the one `Origin` is allowed and the one `X-CSRF-Token` equals the
/// cookie.
pub fn csrf(headers: &HeaderMap, options: &CsrfOptions) -> Result<(), AppError> {
    if has_allowed_origin(headers, options) && has_right_token(headers, options) {
        Ok(())
    } else {
        Err(AppError::new(ErrorCode::Csrf, "Request blocked"))
    }
}

fn has_allowed_origin(headers: &HeaderMap, options: &CsrfOptions) -> bool {
    let origin = single_header(headers, "origin");
    origin.is_some_and(|origin| options.allowed_origins.iter().any(|other| other == origin))
}

fn has_right_token(headers: &HeaderMap, options: &CsrfOptions) -> bool {
    let token = single_header(headers, "x-csrf-token");
    let cookie = read_cookie(headers, options.cookie);
    token
        .zip(cookie)
        .is_some_and(|(token, cookie)| is_same_secret(token, cookie))
}

/// Takes the same time wherever the two differ: `==` may end at the first other byte. The hashes
/// have one length, so `zip` leaves nothing out.
fn is_same_secret(one: &str, other: &str) -> bool {
    let (one, other) = (Sha256::digest(one), Sha256::digest(other));
    let difference = one
        .iter()
        .zip(other.iter())
        .fold(0, |sum, (a, b)| sum | (a ^ b));
    difference == 0
}
