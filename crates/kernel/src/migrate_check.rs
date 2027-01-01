use std::path::Path;

use crate::error::{AppError, ErrorCode};
use crate::migrate::MigrateError;

/// Looks whether each migration has its down script and each down script its migration.
/// Gives the exit code: 0 when all have one, 1 when `err` names a file without a partner.
/// A missing `down/` counts as empty, a missing folder is an error.
pub fn check(_folder: &Path, _out: &mut String, _err: &mut String) -> Result<i32, MigrateError> {
    Err(MigrateError::Database(AppError::new(
        ErrorCode::BadRequest,
        "not built yet",
    )))
}
