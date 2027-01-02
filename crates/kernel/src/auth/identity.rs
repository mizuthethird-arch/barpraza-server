//! Makes the identity of a request from its cookies.

use std::sync::Arc;

use axum::http::HeaderMap;

use serde_json::Value;

use super::jwks::{Audience, Claims, TokenVerifier, session_expired, token_refused};
use super::session_denylist::RevokedSessions;
use crate::error::AppError;
use crate::http::read_cookie;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IdentityKind {
    Staff,
    Customer,
}

/// Who sent this request. Only `Auth` makes one, from a token that it has checked, and nobody can
/// change it: so the fields are private. A layer can put it into the extensions for the guards.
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
        if node_env == "production" {
            Self {
                staff: "__Host-bp_s_at",
                customer: "__Host-bp_c_at",
            }
        } else {
            Self {
                staff: "bp_s_at",
                customer: "bp_c_at",
            }
        }
    }
}

/// What the guards and the gateway layer need to know who sent a request.
pub struct Auth {
    verifier: Arc<TokenVerifier>,
    ended_sessions: Arc<dyn RevokedSessions>,
    cookies: AuthCookies,
}

impl Auth {
    pub fn new(
        verifier: Arc<TokenVerifier>,
        ended_sessions: Arc<dyn RevokedSessions>,
        cookies: AuthCookies,
    ) -> Self {
        Self {
            verifier,
            ended_sessions,
            cookies,
        }
    }

    /// The staff member of the staff cookie, else 401 `session_expired`. 500 when the list of ended
    /// sessions cannot answer.
    pub async fn staff(&self, headers: &HeaderMap) -> Result<Identity, AppError> {
        let claims = self.claims(headers, self.cookies.staff, Audience::Staff);
        self.refuse_ended(staff_identity(&claims.await?)?)
    }

    /// The customer of the customer cookie, with the same errors as `staff`.
    pub async fn customer(&self, headers: &HeaderMap) -> Result<Identity, AppError> {
        let claims = self.claims(headers, self.cookies.customer, Audience::Customer);
        self.refuse_ended(customer_identity(&claims.await?)?)
    }

    async fn claims(
        &self,
        headers: &HeaderMap,
        cookie: &str,
        audience: Audience,
    ) -> Result<Claims, AppError> {
        let token = read_cookie(headers, cookie).ok_or_else(session_expired)?;
        self.verifier.verify(token, audience).await
    }

    fn refuse_ended(&self, identity: Identity) -> Result<Identity, AppError> {
        // A token without a session could not be ended early, so it lets nobody in.
        let session_id = identity.session_id();
        let session_id = session_id.ok_or_else(|| token_refused("claims"))?;
        if self.ended_sessions.is_revoked(session_id)? {
            return Err(token_refused("session_ended"));
        }
        Ok(identity)
    }
}

fn staff_identity(claims: &Claims) -> Result<Identity, AppError> {
    Ok(Identity {
        kind: IdentityKind::Staff,
        venue_id: required_text(claims, "venue_id")?,
        role: required_text(claims, "role")?,
        permissions: permissions(claims)?,
        ..customer_identity(claims)?
    })
}

fn customer_identity(claims: &Claims) -> Result<Identity, AppError> {
    let expires_at = claims.get("exp").and_then(Value::as_u64);
    Ok(Identity {
        kind: IdentityKind::Customer,
        id: required_text(claims, "sub")?,
        venue_id: String::new(),
        role: String::new(),
        permissions: Vec::new(),
        session_id: optional_text(claims, "sid")?,
        device_id: optional_text(claims, "dev")?,
        staff_id: optional_text(claims, "stf")?,
        name: optional_text(claims, "name")?,
        expires_at: expires_at.ok_or_else(|| token_refused("claims"))?,
    })
}

fn required_text(claims: &Claims, name: &str) -> Result<String, AppError> {
    optional_text(claims, name)?.ok_or_else(|| token_refused("claims"))
}

/// None for an empty text too. A claim of another type refuses the token.
fn optional_text(claims: &Claims, name: &str) -> Result<Option<String>, AppError> {
    match claims.get(name) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(text)) if text.is_empty() => Ok(None),
        Some(Value::String(text)) => Ok(Some(text.clone())),
        Some(_) => Err(token_refused("claims")),
    }
}

/// Refuses a token whose `permissions` are not a list of texts.
fn permissions(claims: &Claims) -> Result<Vec<String>, AppError> {
    let list = claims.get("permissions").and_then(Value::as_array);
    let texts = list.and_then(|list| {
        let texts = list.iter().map(|key| key.as_str().map(str::to_string));
        texts.collect()
    });
    texts.ok_or_else(|| token_refused("claims"))
}
