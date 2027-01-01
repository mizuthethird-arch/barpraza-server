use std::path::Path;

use crate::db::DbPool;
use crate::error::{AppError, ErrorCode};
use crate::migrate::MigrateError;

/// Runs `up`, `down <n>` or `status` and adds its lines to `out` and `err`.
/// Gives the exit code: 0 done, 1 refused or busy, 2 wrong arguments. Any other error is passed on.
///
/// `check` needs no pool: the command line calls `migrate_check::check` for it.
pub async fn run(
    _args: &[String],
    _folder: &Path,
    _pool: &DbPool,
    _out: &mut String,
    _err: &mut String,
) -> Result<i32, MigrateError> {
    Err(MigrateError::Database(AppError::new(
        ErrorCode::BadRequest,
        "not built yet",
    )))
}
