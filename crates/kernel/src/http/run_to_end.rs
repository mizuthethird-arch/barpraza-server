//! A request that changes something runs to its end, also when its caller has left.

/// Counts the requests that run in a task of their own, for the shutdown. All copies count together.
/// The server makes one and gives a copy to every router; no static, so that two servers in one
/// process do not wait for each other.
///
/// A request counts before its task is spawned, so that a caller that leaves at once leaves no gap.
#[derive(Clone, Default)]
pub struct RunningRequests {}

impl RunningRequests {
    pub fn new() -> Self {
        Self::default()
    }

    /// Returns when no request runs in a task of its own, at once when there is none. Requests can
    /// still come in afterwards, so the server must have stopped before.
    pub async fn wait_until_idle(&self) {
        // Not built yet.
    }
}
