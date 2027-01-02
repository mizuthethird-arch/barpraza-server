//! The guards of the routes. A route without one is open.

use std::marker::PhantomData;
use std::sync::Arc;

use axum::extract::FromRequestParts;
use axum::http::request::Parts;

use super::identity::{Auth, Identity, IdentityKind};
use crate::error::{AppError, ErrorCode};

/// A permission that a route asks for:
/// `struct ViewOrders; impl Permission for ViewOrders { const KEY: &'static str = "orders.view"; }`
pub trait Permission: Send + Sync + 'static {
    const KEY: &'static str;
}

/// Stands for no permission. It is no `Permission`, so no key can mean "everybody".
pub struct AnyStaff;

/// Lets a staff member in who holds `P`: `RequireStaff<ViewOrders>`. Without `P` every staff member
/// comes in, and the signature of the route shows it.
pub struct RequireStaff<P = AnyStaff> {
    pub identity: Identity,
    permission: PhantomData<P>,
}

impl<S: Send + Sync> FromRequestParts<S> for RequireStaff<AnyStaff> {
    type Rejection = AppError;

    async fn from_request_parts(parts: &mut Parts, _state: &S) -> Result<Self, AppError> {
        Ok(Self {
            identity: staff(parts).await?,
            permission: PhantomData,
        })
    }
}

impl<S: Send + Sync, P: Permission> FromRequestParts<S> for RequireStaff<P> {
    type Rejection = AppError;

    async fn from_request_parts(parts: &mut Parts, _state: &S) -> Result<Self, AppError> {
        let identity = staff(parts).await?;
        if !identity.permissions().iter().any(|key| key == P::KEY) {
            return Err(AppError::new(ErrorCode::Forbidden, "Forbidden"));
        }
        Ok(Self {
            identity,
            permission: PhantomData,
        })
    }
}

/// Lets a customer in.
pub struct RequireCustomer {
    pub identity: Identity,
}

impl<S: Send + Sync> FromRequestParts<S> for RequireCustomer {
    type Rejection = AppError;

    async fn from_request_parts(parts: &mut Parts, _state: &S) -> Result<Self, AppError> {
        let auth = auth(parts)?;
        let identity = match from_gateway(parts, IdentityKind::Customer) {
            Some(identity) => identity,
            None => auth.customer(&parts.headers).await?,
        };
        Ok(Self { identity })
    }
}

async fn staff(parts: &Parts) -> Result<Identity, AppError> {
    let auth = auth(parts)?;
    match from_gateway(parts, IdentityKind::Staff) {
        Some(identity) => Ok(identity),
        None => auth.staff(&parts.headers).await,
    }
}

/// `create_service` puts it there. Asked first, so that a service without it lets nobody in.
fn auth(parts: &Parts) -> Result<&Auth, AppError> {
    let auth = parts.extensions.get::<Arc<Auth>>();
    auth.map(Arc::as_ref)
        .ok_or_else(|| AppError::internal("a guarded route in a service without auth".into()))
}

/// The identity that the gateway layer has already checked. One of the other kind does not count:
/// the guard then looks at its own cookie.
fn from_gateway(parts: &Parts, kind: IdentityKind) -> Option<Identity> {
    let identity = parts.extensions.get::<Identity>()?;
    (identity.kind() == kind).then(|| identity.clone())
}
