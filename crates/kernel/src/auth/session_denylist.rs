//! The sessions that ended in the last hour. Their tokens are still valid, but are refused.

use std::collections::HashMap;
use std::sync::{Arc, LazyLock, Mutex};
use std::time::Duration;

use tokio::time::Instant;

use crate::error::AppError;
use crate::workers::lock;

/// A token must be over by then, with its clock skew: it would let a session in again that has ended.
const KEPT_FOR: Duration = Duration::from_secs(3600);

/// The question of the guards. A trait, so that a test can give a list that fails.
pub trait RevokedSessions: Send + Sync {
    /// An error refuses the request.
    fn is_revoked(&self, session_id: &str) -> Result<bool, AppError>;
}

/// Refuses each id for 3600 s, by the clock of tokio. The list is in memory only.
#[derive(Default)]
pub struct SessionDenylist {
    state: Mutex<DenylistState>,
}

#[derive(Default)]
struct DenylistState {
    is_filled: bool,
    /// Each session id with the time when it came in.
    ended: HashMap<String, Instant>,
}

impl DenylistState {
    fn add(&mut self, session_ids: &[String]) {
        self.ended.retain(|_, since| since.elapsed() < KEPT_FOR);
        let now = Instant::now();
        self.ended
            .extend(session_ids.iter().map(|id| (id.clone(), now)));
    }
}

impl SessionDenylist {
    /// It gives no answer before `fill`.
    pub fn new() -> Self {
        Self::default()
    }

    /// The sessions that ended before the server started. Ids of `revoke` stay.
    pub fn fill(&self, session_ids: &[String]) {
        let mut state = lock(&self.state);
        state.add(session_ids);
        state.is_filled = true;
    }

    /// Refuses these sessions from now on.
    pub fn revoke(&self, session_ids: &[String]) {
        lock(&self.state).add(session_ids);
    }

    /// The number of ids in memory. Old ones leave it with the next `fill` or `revoke`.
    pub fn kept(&self) -> usize {
        lock(&self.state).ended.len()
    }
}

impl RevokedSessions for SessionDenylist {
    /// An error before `fill`: nobody knows yet who has signed out.
    fn is_revoked(&self, session_id: &str) -> Result<bool, AppError> {
        let state = lock(&self.state);
        if !state.is_filled {
            let cause = "the list of ended sessions is not filled";
            return Err(AppError::internal(cause.into()));
        }
        let since = state.ended.get(session_id);
        Ok(since.is_some_and(|since| since.elapsed() < KEPT_FOR))
    }
}

/// The list of this server. Give it to `Auth`; the functions below use it too.
pub fn list() -> Arc<SessionDenylist> {
    static LIST: LazyLock<Arc<SessionDenylist>> = LazyLock::new(Arc::default);
    LIST.clone()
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
