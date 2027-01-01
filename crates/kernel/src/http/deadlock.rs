use crate::error::{AppError, ErrorCode};

/// Runs `work` again when MySQL ended it with a deadlock (1213), 5 attempts in all.
/// Work with an effect outside of the database does not belong here: it would happen twice.
pub async fn retry<T, F>(_work: impl FnMut() -> F) -> Result<T, AppError>
where
    F: Future<Output = Result<T, AppError>>,
{
    Err(AppError::new(ErrorCode::BadRequest, "not built yet"))
}
