use axum::http::HeaderMap;

use crate::error::AppError;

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
        let _ = node_env;
        Self {
            allowed_origins,
            cookie: "",
        }
    }
}

/// Refuses with 403 `csrf`, unless the one `Origin` is allowed and the one `X-CSRF-Token` equals the
/// cookie.
pub fn csrf(headers: &HeaderMap, options: &CsrfOptions) -> Result<(), AppError> {
    let _ = (headers, options);
    Err(AppError::internal("the CSRF check is not built yet".into()))
}
