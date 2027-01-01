//! The cases of `migrate-command.test.ts`, and rows that the original has not.

use std::fs;
use std::io::ErrorKind;
use std::path::PathBuf;

use kernel::migrate::MigrateError;
use kernel::migrate_command;
use sqlx::mysql::MySqlPool;

use crate::common::{database, folder, texts};

const USAGE: &str =
    "usage: bp-migrate up | bp-migrate down <n> | bp-migrate status | bp-migrate check\n";

#[tokio::test]
async fn bp_migrate_commands_up_applies_and_then_reports_nothing_to_apply() {
    let setup = setup("up_applies").await;

    assert_eq!(setup.run(&["up"]).await, done("applied: 0001_a.sql\n"));
    assert_eq!(setup.run(&["up"]).await, done("nothing to apply\n"));
}

#[tokio::test]
async fn bp_migrate_commands_status_lists_each_file_with_its_state() {
    let setup = setup("status_lists").await;

    assert_eq!(setup.run(&["status"]).await, done("pending  0001_a.sql\n"));
}

#[tokio::test]
async fn bp_migrate_commands_down_n_reverts_and_reports_nothing_to_revert_on_an_empty_ledger() {
    let setup = setup("down_n_reverts").await;
    setup.run(&["up"]).await;

    let first = setup.run(&["down", "1"]).await;
    assert_eq!(first, done("reverted: 0001_a.sql\n"));
    let second = setup.run(&["down", "1"]).await;
    assert_eq!(second, done("nothing to revert\n"));
}

#[tokio::test]
async fn bp_migrate_commands_answers_1_when_a_down_script_is_missing() {
    let setup = setup("down_script_is_missing").await;
    setup.run(&["up"]).await;
    fs::remove_file(setup.folder.join("down/0001_a.down.sql")).expect("the script is removed");

    assert_eq!(
        setup.run(&["down", "1"]).await,
        refused("migration 0001_a.sql has no down script in down/\n")
    );
}

#[tokio::test]
async fn bp_migrate_commands_answers_1_when_an_applied_file_changed() {
    let setup = setup("applied_file_changed").await;
    setup.run(&["up"]).await;
    setup.write("0001_a.sql", "CREATE TABLE a (id BIGINT);");

    assert_eq!(
        setup.run(&["up"]).await,
        refused(
            "applied migration 0001_a.sql has changed since it ran; \
             restore the file or add a new migration\n"
        )
    );
}

/// The first 8 rows are those of the original.
#[tokio::test]
async fn bp_migrate_commands_answers_2_with_usage_for() {
    let setup = setup("usage").await;
    let rows: [&[&str]; 13] = [
        &[],
        &["nope"],
        &["down"],
        &["down", "0"],
        &["down", "x"],
        &["down", "1", "2"],
        &["up", "extra"],
        &["status", "x"],
        // Rust reads the next two as the number 1, the original does not.
        &["down", "+1"],
        &["down", "01"],
        &["down", "-1"],
        &["down", ""],
        &["check", "extra"],
    ];

    let mut faults = Vec::new();
    for args in rows {
        let args: Vec<String> = args.iter().map(ToString::to_string).collect();
        let (mut out, mut err) = (String::new(), String::new());
        let result =
            migrate_command::run(&args, &setup.folder, &setup.pool, &mut out, &mut err).await;
        if !matches!(result, Ok(2)) || !out.is_empty() || err != USAGE {
            faults.push(format!("{args:?}: {result:?}, out {out:?}, err {err:?}"));
        }
    }
    assert!(faults.is_empty(), "{faults:#?}");
}

#[tokio::test]
async fn bp_migrate_commands_rethrows_unexpected_errors() {
    let setup = setup("rethrows").await;
    let up = ["up".to_string()];
    let (mut out, mut err) = (String::new(), String::new());

    setup.write("0001_a.sql", "CREATE TABEL a (id INT);");
    let broken = migrate_command::run(&up, &setup.folder, &setup.pool, &mut out, &mut err).await;
    fs::remove_dir_all(&setup.folder).expect("the folder is removed");
    let missing = migrate_command::run(&up, &setup.folder, &setup.pool, &mut out, &mut err).await;

    assert!(
        matches!(&broken, Err(MigrateError::Statement { .. })),
        "{broken:?}"
    );
    let Err(MigrateError::Read { source, .. }) = missing else {
        panic!("there is no folder: {missing:?}");
    };
    assert_eq!(source.kind(), ErrorKind::NotFound);
    assert_eq!((out.as_str(), err.as_str()), ("", ""));
}

#[tokio::test]
async fn several_files_stand_in_one_line_and_each_state_in_its_column() {
    let setup = setup("several_files").await;
    setup.write("0002_b.sql", "CREATE TABLE b (id INT);");
    setup.write("down/0002_b.down.sql", "DROP TABLE b;");

    let up = setup.run(&["up"]).await;
    assert_eq!(up, done("applied: 0001_a.sql, 0002_b.sql\n"));

    setup.write("0002_b.sql", "CREATE TABLE b (id BIGINT);");
    setup.write("0003_c.sql", "CREATE TABLE c (id INT);");
    let status = setup.run(&["status"]).await;
    assert_eq!(
        status,
        done("applied  0001_a.sql\nchanged  0002_b.sql\npending  0003_c.sql\n")
    );

    let down = setup.run(&["down", "2"]).await;
    assert_eq!(down, done("reverted: 0002_b.sql, 0001_a.sql\n"));
}

/// As in the original: more than there are means all, however large the number is.
#[tokio::test]
async fn a_number_too_large_for_the_machine_reverts_all() {
    let setup = setup("number_too_large").await;
    setup.write("0002_b.sql", "CREATE TABLE b (id INT);");
    setup.write("down/0002_b.down.sql", "DROP TABLE b;");
    setup.run(&["up"]).await;

    let down = setup.run(&["down", "99999999999999999999999"]).await;

    assert_eq!(down, done("reverted: 0002_b.sql, 0001_a.sql\n"));
}

/// Takes 10 seconds: so long the runner waits for the lock.
#[tokio::test]
async fn a_busy_lock_answers_1_and_says_why() {
    let setup = setup("busy_lock").await;
    let mut other = setup.pool.acquire().await.expect("a connection");
    let taken: i64 =
        sqlx::query_scalar("SELECT GET_LOCK(SHA2(CONCAT('migrate ', DATABASE()), 256), 0)")
            .fetch_one(&mut *other)
            .await
            .expect("MySQL answers");
    assert_eq!(taken, 1);

    let (code, out, err) = setup.run(&["up"]).await;

    assert_eq!((code, out.as_str()), (1, ""));
    assert_eq!(err, format!("{}\n", MigrateError::Busy));
    assert!(err.contains("another migration is running"), "{err}");
    assert!(texts(&setup.pool, "SHOW TABLES LIKE 'a'").await.is_empty());
}

struct Setup {
    pool: MySqlPool,
    folder: PathBuf,
}

/// An empty database and a folder with one migration.
async fn setup(test: &str) -> Setup {
    let db = database(file!(), test).await;
    let setup = Setup {
        pool: db.pool(4),
        folder: folder(&db.name),
    };
    setup.write("0001_a.sql", "CREATE TABLE a (id INT);");
    setup.write("down/0001_a.down.sql", "DROP TABLE a;");
    setup
}

impl Setup {
    fn write(&self, file: &str, text: &str) {
        fs::write(self.folder.join(file), text).expect("the file is written");
    }

    /// The exit code, the lines of `out` and the lines of `err`.
    async fn run(&self, args: &[&str]) -> (i32, String, String) {
        let args: Vec<String> = args.iter().map(ToString::to_string).collect();
        let (mut out, mut err) = (String::new(), String::new());
        let code = migrate_command::run(&args, &self.folder, &self.pool, &mut out, &mut err)
            .await
            .expect("the command runs");
        (code, out, err)
    }
}

fn done(lines: &str) -> (i32, String, String) {
    (0, lines.to_string(), String::new())
}

fn refused(lines: &str) -> (i32, String, String) {
    (1, String::new(), lines.to_string())
}
