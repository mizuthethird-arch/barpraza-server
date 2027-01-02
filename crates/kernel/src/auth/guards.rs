//! The guards of the routes. A route without one is open.

use std::marker::PhantomData;

use axum::extract::FromRequestParts;
use axum::http::request::Parts;

use super::identity::Identity;
use crate::error::AppError;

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
        staff(parts).await
    }
}

impl<S: Send + Sync, P: Permission> FromRequestParts<S> for RequireStaff<P> {
    type Rejection = AppError;

    async fn from_request_parts(parts: &mut Parts, _state: &S) -> Result<Self, AppError> {
        staff(parts).await
    }
}

async fn staff<P>(parts: &mut Parts) -> Result<RequireStaff<P>, AppError> {
    let _ = parts;
    Err(AppError::internal("the guard is not built yet".into()))
}

/// Lets a customer in.
pub struct RequireCustomer {
    pub identity: Identity,
}

impl<S: Send + Sync> FromRequestParts<S> for RequireCustomer {
    type Rejection = AppError;

    async fn from_request_parts(parts: &mut Parts, _state: &S) -> Result<Self, AppError> {
        let _ = parts;
        Err(AppError::internal("the guard is not built yet".into()))
    }
}
