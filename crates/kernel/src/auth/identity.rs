//! Makes the identity of a request from its cookies.

use std::sync::Arc;

use axum::http::HeaderMap;

use super::jwks::TokenVerifier;
use super::session_denylist::RevokedSessions;
use crate::error::AppError;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IdentityKind {
    Staff,
    Customer,
}

/// Who sent this request. Only `Auth` makes one, from a token that it has checked, and nobody can
/// change it: so the fields are private. The gateway layer puts it into the extensions.
#[derive(Clone, Debug)]
pub struct Identity {
    kind: IdentityKind,
    id: String,
    venue_id: String,
    role: String,
    permissions: Vec<String>,
    session_id: Option<String>,
    device_id: Option<String>,
    staff_id: Option<String>,
    name: Option<String>,
    expires_at: u64,
}

impl Identity {
    pub fn kind(&self) -> IdentityKind {
        self.kind
    }

    /// The claim `sub`: the user or the customer. Never empty.
    pub fn id(&self) -> &str {
        &self.id
    }

    /// The claim `venue_id`. Never empty for staff, always empty for a customer.
    pub fn venue_id(&self) -> &str {
        &self.venue_id
    }

    /// The claim `role`. Never empty for staff, always empty for a customer.
    pub fn role(&self) -> &str {
        &self.role
    }

    /// The claim `permissions`. Empty for a customer.
    pub fn permissions(&self) -> &[String] {
        &self.permissions
    }

    /// The claim `sid`.
    pub fn session_id(&self) -> Option<&str> {
        self.session_id.as_deref()
    }

    /// The claim `dev`.
    pub fn device_id(&self) -> Option<&str> {
        self.device_id.as_deref()
    }

    /// The claim `stf`.
    pub fn staff_id(&self) -> Option<&str> {
        self.staff_id.as_deref()
    }

    /// The claim `name`.
    pub fn name(&self) -> Option<&str> {
        self.name.as_deref()
    }

    /// The claim `exp`, in seconds since 1970.
    pub fn expires_at(&self) -> u64 {
        self.expires_at
    }
}

/// The names of the two cookies with a token.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AuthCookies {
    pub staff: &'static str,
    pub customer: &'static str,
}

impl AuthCookies {
    /// `bp_s_at` and `bp_c_at`, with `__Host-` when NODE_ENV is `production`.
    pub fn for_env(node_env: &str) -> Self {
        let _ = node_env;
        Self {
            staff: "",
            customer: "",
        }
    }
}

/// What the guards and the gateway layer need to know who sent a request.
pub struct Auth {}

impl Auth {
    pub fn new(
        verifier: Arc<TokenVerifier>,
        ended_sessions: Arc<dyn RevokedSessions>,
        cookies: AuthCookies,
    ) -> Self {
        let _ = (verifier, ended_sessions, cookies);
        Self {}
    }

    /// The staff member of the staff cookie, else 401 `session_expired`.
    pub async fn staff(&self, headers: &HeaderMap) -> Result<Identity, AppError> {
        let _ = headers;
        Err(AppError::internal("the identity is not built yet".into()))
    }

    /// The customer of the customer cookie, else 401 `session_expired`.
    pub async fn customer(&self, headers: &HeaderMap) -> Result<Identity, AppError> {
        let _ = headers;
        Err(AppError::internal("the identity is not built yet".into()))
    }
}
