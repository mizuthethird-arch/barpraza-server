//! The cases of `migrate-check.test.ts`, and one row more.

use std::fs;
use std::path::Path;

use kernel::migrate::MigrateError;
use kernel::migrate_check::check;

use crate::common::folder;

#[test]
fn bp_migrate_check_passes_when_every_migration_has_a_down_file() {
    let folder = folder("check_passes");
    write(&folder, &["0001_a.sql", "down/0001_a.down.sql"]);

    assert_eq!(run(&folder), (0, ALL_GOOD.to_string(), String::new()));
}

#[test]
fn bp_migrate_check_fails_and_names_each_migration_without_a_down_file() {
    let folder = folder("check_names_each_migration");
    write(
        &folder,
        &["0001_a.sql", "0002_b.sql", "down/0001_a.down.sql"],
    );

    assert_eq!(run(&folder), refused("no down script for 0002_b.sql\n"));
}

#[test]
fn bp_migrate_check_fails_when_the_down_folder_does_not_exist() {
    let folder = folder("check_no_down_folder");
    fs::remove_dir(folder.join("down")).expect("the folder is removed");
    write(&folder, &["0001_a.sql"]);

    assert_eq!(run(&folder), refused("no down script for 0001_a.sql\n"));
}

#[test]
fn bp_migrate_check_fails_when_a_down_file_has_no_matching_migration() {
    let folder = folder("check_no_matching_migration");
    write(&folder, &["down/0009_old.down.sql"]);

    assert_eq!(
        run(&folder),
        refused("down script 0009_old.down.sql has no migration\n")
    );
}

#[test]
fn bp_migrate_check_passes_for_an_empty_folder() {
    let folder = folder("check_empty_folder");

    assert_eq!(run(&folder), (0, ALL_GOOD.to_string(), String::new()));
}

/// Stricter than the original: a folder that is not there is an error too, so a typing error in
/// the path is not green.
#[test]
fn bp_migrate_check_rethrows_an_error_that_is_not_a_missing_folder() {
    let folder = folder("check_not_a_folder");
    fs::write(folder.join("file.txt"), "x").expect("the file is written");

    for name in ["file.txt", "no_such_folder"] {
        let place = folder.join(name);
        let (mut out, mut err) = (String::new(), String::new());
        let result = check(&place, &mut out, &mut err);
        assert!(
            matches!(&result, Err(MigrateError::Read { path, .. }) if *path == place),
            "{name}: {result:?}"
        );
        assert_eq!((out.as_str(), err.as_str()), ("", ""), "{name}");
    }
}

/// The disk gives the names in any order.
#[test]
fn all_faults_are_named_in_the_order_of_the_names() {
    let folder = folder("check_all_faults");
    write(
        &folder,
        &["0003_c.sql", "0001_a.sql", "0002_b.sql", "notes.txt"],
    );
    write(&folder, &["down/0009_z.down.sql", "down/0008_y.down.sql"]);

    let lines = "no down script for 0001_a.sql\n\
                 no down script for 0002_b.sql\n\
                 no down script for 0003_c.sql\n\
                 down script 0008_y.down.sql has no migration\n\
                 down script 0009_z.down.sql has no migration\n";
    assert_eq!(run(&folder), refused(lines));
}

const ALL_GOOD: &str = "every migration has a down script\n";

/// The exit code, the lines of `out` and the lines of `err`.
fn run(folder: &Path) -> (i32, String, String) {
    let (mut out, mut err) = (String::new(), String::new());
    let code = check(folder, &mut out, &mut err).expect("the check runs");
    (code, out, err)
}

fn refused(lines: &str) -> (i32, String, String) {
    (1, String::new(), lines.to_string())
}

fn write(folder: &Path, files: &[&str]) {
    for file in files {
        fs::write(folder.join(file), "SELECT 1;").expect("the file is written");
    }
}
