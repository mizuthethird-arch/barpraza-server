use axum::http::HeaderMap;
use serde_json::Value;

use super::single_header;
use crate::auth::{Audience, Claims, Identity, TokenVerifier};
use crate::error::{AppError, ErrorCode};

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
    let proof = single_header(headers, "x-pin-confirmation").ok_or_else(pin_required)?;
    let claims = verifier.verify(proof, Audience::PinConfirmation).await;
    // The verifier has logged why.
    let claims = claims.map_err(|_| pin_required())?;
    if has_claim(&claims, "stf", identity.staff_id())
        && has_claim(&claims, "sid", identity.session_id())
    {
        Ok(())
    } else {
        Err(pin_required())
    }
}

/// False when the identity has no such value: a proof without the claim must not match it.
fn has_claim(claims: &Claims, name: &str, expected: Option<&str>) -> bool {
    let found = claims.get(name).and_then(Value::as_str);
    expected.is_some() && found == expected
}

fn pin_required() -> AppError {
    let message = "Confirm your PIN to make this change";
    AppError::new(ErrorCode::PinRequired, message)
}
