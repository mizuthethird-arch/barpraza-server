use std::io;
use std::path::Path;

use crate::migrate::{MigrateError, down_name, sql_files};

/// Looks whether each migration has its down script and each down script its migration.
/// Gives the exit code: 0 when all have one, 1 when `err` names a file without a partner.
/// A missing `down/` counts as empty, a missing folder is an error.
pub fn check(folder: &Path, out: &mut String, err: &mut String) -> Result<i32, MigrateError> {
    let migrations = sql_files(folder)?;
    let scripts = down_scripts(folder)?;
    let expected: Vec<String> = migrations.iter().map(|name| down_name(name)).collect();

    let mut problems = String::new();
    for (migration, script) in migrations.iter().zip(&expected) {
        if !scripts.contains(script) {
            problems.push_str(&format!("no down script for {migration}\n"));
        }
    }
    for script in &scripts {
        if !expected.contains(script) {
            problems.push_str(&format!("down script {script} has no migration\n"));
        }
    }

    if problems.is_empty() {
        out.push_str("every migration has a down script\n");
        Ok(0)
    } else {
        err.push_str(&problems);
        Ok(1)
    }
}

fn down_scripts(folder: &Path) -> Result<Vec<String>, MigrateError> {
    match sql_files(&folder.join("down")) {
        Err(MigrateError::Read { source, .. }) if source.kind() == io::ErrorKind::NotFound => {
            Ok(Vec::new())
        }
        result => result,
    }
}
