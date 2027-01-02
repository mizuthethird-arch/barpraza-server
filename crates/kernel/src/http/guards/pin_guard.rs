use axum::http::HeaderMap;

use crate::auth::{Identity, TokenVerifier};
use crate::error::AppError;

/// Refuses with 403 `pin_required`, unless `X-Pin-Confirmation` holds the proof of identity that the
/// staff member of this session has just typed the PIN. The proof names the staff member as `stf` and
/// the session as `sid`, and one without either is refused.
///
/// It takes the whole `Identity` and not two texts: nobody can swap the staff id and the session,
/// and an identity without a staff id is refused here and not by each caller.
pub async fn pin_guard(
    headers: &HeaderMap,
    identity: &Identity,
    verifier: &TokenVerifier,
) -> Result<(), AppError> {
    let _ = (headers, identity, verifier);
    Err(AppError::internal("the PIN guard is not built yet".into()))
}
