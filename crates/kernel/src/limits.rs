//! Places for work that needs much memory: the checks of passwords and PINs, and the pictures.

use std::sync::Arc;

use tokio::sync::OwnedSemaphorePermit;

use crate::error::{AppError, ErrorCode};

/// The line is full, or the wait was too long.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Busy;

impl From<Busy> for AppError {
    fn from(_busy: Busy) -> Self {
        Self::new(ErrorCode::Internal, "not built")
    }
}

/// A place for the checks of one request. It is free again when this is dropped and no check runs.
#[derive(Debug)]
pub struct HashPlace {
    _permit: Arc<OwnedSemaphorePermit>,
}

impl HashPlace {
    /// Runs one hash or check on the blocking pool. `&mut`: one place runs one check at a time.
    /// A panic is an internal error with the cause `panic`.
    pub async fn run<T>(
        &mut self,
        _work: impl FnOnce() -> T + Send + 'static,
    ) -> Result<T, AppError>
    where
        T: Send + 'static,
    {
        Err(AppError::internal("not built".into()))
    }
}

/// For sign-in, registration, reset and invitation: 3 places, 100 callers wait, each at most 10 s.
pub async fn password_place() -> Result<HashPlace, Busy> {
    Err(Busy)
}

/// For the PIN checks of paired devices: 1 place of its own, a wait of at most 10 s.
pub async fn pin_place() -> Result<HashPlace, Busy> {
    Err(Busy)
}

/// Runs one picture at a time on the blocking pool. A panic is an internal error, as in `run`.
pub async fn picture_decode<T>(_work: impl FnOnce() -> T + Send + 'static) -> Result<T, AppError>
where
    T: Send + 'static,
{
    Err(AppError::internal("not built".into()))
}
