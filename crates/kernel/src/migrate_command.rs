use std::path::Path;

use crate::db::DbPool;
use crate::migrate::{MigrateError, MigrationState, migrate_down, migrate_status, run_migrations};

const USAGE: &str =
    "usage: bp-migrate up | bp-migrate down <n> | bp-migrate status | bp-migrate check\n";

/// Runs `up`, `down <n>` or `status` and adds its lines to `out` and `err`.
/// Gives the exit code: 0 done, 1 refused or busy, 2 wrong arguments. Any other error is passed on.
///
/// `check` needs no pool: the command line calls `migrate_check::check` for it.
pub async fn run(
    args: &[String],
    folder: &Path,
    pool: &DbPool,
    out: &mut String,
    err: &mut String,
) -> Result<i32, MigrateError> {
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let result = match args.as_slice() {
        ["up"] => up(pool, folder).await,
        ["down", count] if is_count(count) => down(pool, folder, count).await,
        ["status"] => status(pool, folder).await,
        _ => {
            err.push_str(USAGE);
            return Ok(2);
        }
    };

    match result {
        Ok(lines) => {
            out.push_str(&lines);
            Ok(0)
        }
        Err(
            error @ (MigrateError::Changed(_) | MigrateError::MissingDown(_) | MigrateError::Busy),
        ) => {
            err.push_str(&format!("{error}\n"));
            Ok(1)
        }
        Err(error) => Err(error),
    }
}

/// Only digits, and the first one is not 0.
fn is_count(text: &str) -> bool {
    !text.is_empty() && !text.starts_with('0') && text.bytes().all(|byte| byte.is_ascii_digit())
}

async fn up(pool: &DbPool, folder: &Path) -> Result<String, MigrateError> {
    let applied = run_migrations(pool, folder).await?;
    if applied.is_empty() {
        return Ok("nothing to apply\n".to_string());
    }
    Ok(format!("applied: {}\n", applied.join(", ")))
}

async fn down(pool: &DbPool, folder: &Path, count: &str) -> Result<String, MigrateError> {
    // Only a number that is too large cannot be read here: it means all.
    let steps = count.parse().unwrap_or(usize::MAX);
    let reverted = migrate_down(pool, steps, folder).await?;
    if reverted.is_empty() {
        return Ok("nothing to revert\n".to_string());
    }
    Ok(format!("reverted: {}\n", reverted.join(", ")))
}

async fn status(pool: &DbPool, folder: &Path) -> Result<String, MigrateError> {
    let mut lines = String::new();
    for file in migrate_status(pool, folder).await? {
        let state = match file.state {
            MigrationState::Applied => "applied",
            MigrationState::Pending => "pending",
            MigrationState::Changed => "changed",
        };
        lines.push_str(&format!("{state:<9}{}\n", file.name));
    }
    Ok(lines)
}
