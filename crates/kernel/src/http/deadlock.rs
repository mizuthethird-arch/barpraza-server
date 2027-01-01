use crate::error::AppError;

const MYSQL_DEADLOCK: u16 = 1213;
const ATTEMPTS: u32 = 5;

/// Runs `work` again when MySQL ended it with a deadlock (1213), 5 attempts in all.
/// Work with an effect outside of the database does not belong here: it would happen twice.
/// Safe to repeat, because MySQL has rolled the whole transaction back. So `work` begins it itself.
pub async fn retry<T, F>(mut work: impl FnMut() -> F) -> Result<T, AppError>
where
    F: Future<Output = Result<T, AppError>>,
{
    for _ in 1..ATTEMPTS {
        match work().await {
            Err(error) if error.mysql_code() == Some(MYSQL_DEADLOCK) => {}
            result => return result,
        }
    }
    work().await
}
