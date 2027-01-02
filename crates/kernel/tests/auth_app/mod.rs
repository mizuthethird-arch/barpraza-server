//! A service with guarded routes, and a list of ended sessions that can fail.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use axum::extract::Request;
use axum::http::HeaderValue;
use axum::routing::get;
use axum::{Extension, Json, Router};
use kernel::auth::{
    Auth, AuthCookies, Identity, IdentityKind, Permission, RequireCustomer, RequireStaff,
    RevokedSessions, TokenVerifier,
};
use kernel::error::AppError;
use kernel::http::{ServiceOptions, create_service};
use kernel::logging::RequestId;
use serde_json::{Value, json};

use crate::auth_tools::{ISSUER, Source};
use crate::http_tools::{Answer, bare, error, send};

pub struct ViewOrders;

impl Permission for ViewOrders {
    const KEY: &'static str = "orders.view";
}

/// The list of ended sessions. It counts how often it is asked.
#[derive(Default)]
pub struct Ended {
    ids: Mutex<Vec<String>>,
    pub broken: AtomicBool,
    pub asked: AtomicUsize,
}

impl Ended {
    pub fn end(&self, session_id: &str) {
        let mut ids = self.ids.lock().unwrap_or_else(PoisonError::into_inner);
        ids.push(session_id.to_string());
    }
}

impl RevokedSessions for Ended {
    fn is_revoked(&self, session_id: &str) -> Result<bool, AppError> {
        self.asked.fetch_add(1, Ordering::SeqCst);
        if self.broken.load(Ordering::SeqCst) {
            return Err(AppError::internal("the list is broken".into()));
        }
        let ids = self.ids.lock().unwrap_or_else(PoisonError::into_inner);
        Ok(ids.iter().any(|id| id == session_id))
    }
}

/// The names of the cookies are those of `env`.
pub fn auth(source: &Arc<Source>, ended: Arc<dyn RevokedSessions>, env: &str) -> Arc<Auth> {
    let verifier = Arc::new(TokenVerifier::new(ISSUER, source.clone()));
    Arc::new(Auth::new(verifier, ended, AuthCookies::for_env(env)))
}

/// Three guarded routes that count their runs and answer with the identity that they got.
#[derive(Clone, Default)]
pub struct Runs(Arc<AtomicUsize>);

impl Runs {
    pub fn count(&self) -> usize {
        self.0.load(Ordering::SeqCst)
    }

    pub fn routes(&self) -> Router {
        let runs = self.clone();
        let orders = async move |staff: RequireStaff<ViewOrders>, id: Extension<RequestId>| {
            runs.answer(&staff.identity, &id)
        };
        let runs = self.clone();
        let any_staff = async move |staff: RequireStaff, id: Extension<RequestId>| {
            runs.answer(&staff.identity, &id)
        };
        let runs = self.clone();
        let me = async move |customer: RequireCustomer, id: Extension<RequestId>| {
            runs.answer(&customer.identity, &id)
        };
        Router::new()
            .route("/orders", get(orders))
            .route("/any-staff", get(any_staff))
            .route("/me", get(me))
    }

    fn answer(&self, identity: &Identity, request_id: &RequestId) -> Json<Value> {
        self.0.fetch_add(1, Ordering::SeqCst);
        let kind = match identity.kind() {
            IdentityKind::Staff => "staff",
            IdentityKind::Customer => "customer",
        };
        Json(json!({
            "kind": kind,
            "id": identity.id(),
            "venue_id": identity.venue_id(),
            "role": identity.role(),
            "permissions": identity.permissions(),
            "session_id": identity.session_id(),
            "device_id": identity.device_id(),
            "staff_id": identity.staff_id(),
            "name": identity.name(),
            "expires_at": identity.expires_at(),
            "request_id": request_id.0,
        }))
    }
}

pub fn service(auth: Option<Arc<Auth>>, routes: Router) -> Router {
    let options = ServiceOptions::new(|| async { true });
    let options = match auth {
        Some(auth) => options.auth(auth),
        None => options,
    };
    create_service(options, routes)
}

/// A GET with these headers. Each pair is a header of its own.
pub fn request(path: &str, headers: &[(&'static str, &str)]) -> Request {
    let mut request = bare("GET", path);
    for (name, value) in headers {
        let value = HeaderValue::from_bytes(value.as_bytes()).expect("the header is valid");
        request.headers_mut().append(*name, value);
    }
    request
}

pub async fn get_with_cookie(app: &Router, path: &str, cookie: &str) -> Answer {
    send(app, request(path, &[("cookie", cookie)])).await
}

/// None when the answer has this status and, for an error, the whole body that belongs to it.
pub fn fault(name: &str, answer: &Answer, status: u16) -> Option<String> {
    let body = match status {
        200 => answer.json(),
        401 => error("session_expired", "Session expired"),
        403 => error("forbidden", "Forbidden"),
        _ => error("internal", "Internal server error"),
    };
    let is_right = answer.status == status && answer.json() == body;
    let text = &answer.text;
    (!is_right).then(|| format!("{name}: {} {text}, not {status}", answer.status))
}
