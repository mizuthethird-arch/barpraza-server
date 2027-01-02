//! The sessions that ended in the last hour. Their tokens are still valid, but are refused.

use crate::error::AppError;

/// The question of the guards. A trait, so that a test can give a list that fails.
pub trait RevokedSessions: Send + Sync {
    /// An error refuses the request.
    fn is_revoked(&self, session_id: &str) -> Result<bool, AppError>;
}

/// Keeps each id 3600 s in memory, by the clock of tokio.
#[derive(Default)]
pub struct SessionDenylist {}

impl SessionDenylist {
    /// It knows nothing before `fill`.
    pub fn new() -> Self {
        Self {}
    }

    /// The sessions that ended before the server started. Ids of `revoke` stay.
    pub fn fill(&self, session_ids: &[String]) {
        let _ = session_ids;
    }

    /// Refuses these sessions from now on.
    pub fn revoke(&self, session_ids: &[String]) {
        let _ = session_ids;
    }

    /// The number of ids in memory.
    pub fn kept(&self) -> usize {
        0
    }
}

impl RevokedSessions for SessionDenylist {
    /// An error before `fill`: nobody knows yet who has signed out.
    fn is_revoked(&self, session_id: &str) -> Result<bool, AppError> {
        let _ = session_id;
        Err(not_built())
    }
}

/// The list of this server. The wiring gives it to `Auth`; the modules use the functions below.
pub fn list() -> &'static SessionDenylist {
    static LIST: SessionDenylist = SessionDenylist {};
    &LIST
}

pub fn fill(session_ids: &[String]) {
    list().fill(session_ids);
}

pub fn revoke(session_ids: &[String]) {
    list().revoke(session_ids);
}

pub fn is_revoked(session_id: &str) -> Result<bool, AppError> {
    list().is_revoked(session_id)
}

fn not_built() -> AppError {
    AppError::internal("the list of ended sessions is not built yet".into())
}
