//! The databases of the tests. The first nine cases are those of `containers`,
//! `migration-round-trip` and `reuse.test.ts`.

mod child_file;
mod dropped_file;
mod locked_file;
mod other_file;

use std::collections::{BTreeSet, HashMap};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, OnceLock};
use std::thread;
use std::time::Duration;

use kernel::db::DbPool;
use kernel::messaging::relay::start_relay;
use serde_json::{Value, json};
use sqlx::mysql::MySqlPool;
use sqlx::{AssertSqlSafe, raw_sql};
use testkit::db::{
    create_database, database_name, file_database, folder_round_trip, migration_round_trip,
    refuse_server_of_the_bar, start_bus, start_mysql,
};
use tokio::time::{Instant, sleep, timeout};

const KERNEL_MIGRATIONS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../kernel/migrations");

/// Set when a test runs its own program again.
const CHILD: &str = "TEST_DATABASES_CHILD";

/// Tables of each kind and a view. Three tables have rows of the migration.
const TABLES: &str = "
CREATE TABLE roles (id INT PRIMARY KEY, name VARCHAR(20) NOT NULL,
  shout VARCHAR(20) AS (UPPER(name)) STORED, whisper VARCHAR(20) AS (LOWER(name)) VIRTUAL);
CREATE TABLE people (id INT AUTO_INCREMENT PRIMARY KEY, role_id INT NOT NULL, name VARCHAR(20),
  FOREIGN KEY (role_id) REFERENCES roles (id));
CREATE TABLE `order` (`key` VARCHAR(20) PRIMARY KEY, `a b` JSON, raw VARBINARY(4));
CREATE TABLE notes (id INT AUTO_INCREMENT PRIMARY KEY, text VARCHAR(50));
CREATE VIEW names AS SELECT name FROM people;
INSERT INTO roles (id, name) VALUES (1, 'Owner'), (2, 'Floor');
INSERT INTO people (role_id, name) VALUES (1, 'Zé 🍋');
INSERT INTO `order` VALUES ('first', '{\"n\": 1}', x'00FF');";

#[tokio::test]
async fn startmysql_runs_the_migrations_of_a_folder_in_a_new_database() {
    let db = create_database(tables(), "runs_the_migrations").await;
    assert!(
        texts(&db.pool, "SHOW TABLES")
            .await
            .contains(&"notes".to_string())
    );
    db.drop().await;
}

#[tokio::test]
async fn startmysql_gives_each_call_its_own_database() {
    let empty = folder("empty", &[]);
    let first = create_database(tables(), "its_own_1").await;
    let second = create_database(&empty, "its_own_2").await;

    assert_ne!(first.name, second.name);
    assert_eq!(
        texts(&second.pool, "SELECT DATABASE()").await,
        [second.name.as_str()]
    );
    let tables = texts(&second.pool, "SHOW TABLES").await;
    assert!(!tables.contains(&"notes".to_string()), "{tables:?}");
    first.drop().await;
    second.drop().await;
}

#[tokio::test]
async fn startmysql_removes_the_database_on_drop() {
    let server = start_mysql().await;
    let own = create_database(tables(), "removed_on_drop").await;
    let of_the_file = dropped_file::database(tables()).await;

    for db in [own, of_the_file] {
        let name = db.name.clone();
        assert!(databases(&server, &name).await.contains(&name));
        db.drop().await;
        // Nor the one that keeps the rows.
        assert!(databases(&server, &name).await.is_empty());
    }

    // The next test of the file finds its database all the same.
    let again = dropped_file::database(tables()).await;
    let roles = texts(&again.pool, "SELECT name FROM roles ORDER BY id").await;
    assert_eq!(roles, ["Owner", "Floor"]);
    again.drop().await;
}

#[tokio::test]
async fn startrabbit_declares_bp_events_and_delivers_a_published_event_to_a_test_queue() {
    let messages = deliver("delivers", "orders.created", json!({ "hello": "world" })).await;
    let body = json!({ "id": "event", "data": { "hello": "world" } });
    assert_eq!(
        messages,
        [(
            "test.orders".to_string(),
            "orders.created".to_string(),
            body
        )]
    );
}

#[tokio::test]
async fn startrabbit_does_not_deliver_a_routing_key_the_queue_is_not_bound_to() {
    let messages = deliver("does_not_deliver", "staff.invited", json!({})).await;
    let queues: Vec<&str> = messages.iter().map(|(queue, ..)| queue.as_str()).collect();
    assert_eq!(queues, ["test.staff"]);
}

/// Puts an event into an outbox, waits for the relay, and gives every message on the bus.
async fn deliver(test: &str, event_type: &str, data: Value) -> Vec<(String, String, Value)> {
    let module = create_database(Path::new(KERNEL_MIGRATIONS), test).await;
    let bus = start_bus().await;
    sqlx::query(
        "INSERT INTO outbox (id, type, payload, occurred_at) VALUES ('event', ?, ?, NOW(3))",
    )
    .bind(event_type)
    .bind(json!({ "id": "event", "data": data }))
    .execute(&module.pool)
    .await
    .expect("the event is written");

    let subscriptions = [
        ("orders.created", "test.orders"),
        ("staff.invited", "test.staff"),
    ]
    .map(|(event_type, queue)| (event_type.to_string(), vec![queue.to_string()]));
    let relay = start_relay(
        test,
        module.pool.clone(),
        bus.pool.clone(),
        HashMap::from(subscriptions),
    );
    let started = Instant::now();
    let published = "SELECT id FROM outbox WHERE published_at IS NOT NULL";
    while texts(&module.pool, published).await.is_empty() {
        assert!(started.elapsed() < Duration::from_secs(10), "no message");
        sleep(Duration::from_millis(10)).await;
    }
    relay.stop().await;
    module.drop().await;

    sqlx::query_as("SELECT queue, type, payload FROM queue_messages")
        .fetch_all(&bus.pool)
        .await
        .expect("the messages are read")
}

#[tokio::test]
async fn migrationroundtrip_passes_when_down_removes_what_up_created_and_up_gives_the_same_schema_again()
 {
    let good = folder(
        "good",
        &[
            (
                "0001_items",
                "CREATE TABLE round_trip_items (id INT PRIMARY KEY);",
                "DROP TABLE round_trip_items;",
            ),
            (
                "0002_name",
                "ALTER TABLE round_trip_items ADD COLUMN name VARCHAR(20);",
                "ALTER TABLE round_trip_items DROP COLUMN name;",
            ),
        ],
    );
    assert_eq!(folder_round_trip(&good).await, Ok(()));
    assert_eq!(migration_round_trip("identity").await, Ok(()));
    assert_nothing_left("round_trip_items").await;
}

#[tokio::test]
async fn migrationroundtrip_fails_when_a_down_script_leaves_a_table_behind() {
    let leaves = folder(
        "leaves_a_table",
        &[(
            "0001_items",
            "CREATE TABLE left_items (id INT PRIMARY KEY); CREATE TABLE gone (id INT);",
            "DROP TABLE gone;",
        )],
    );
    let error = folder_round_trip(&leaves).await.expect_err("a table stays");
    assert!(
        error.ends_with("tables left after down: left_items"),
        "{error}"
    );
    // Also after an error.
    assert_nothing_left("left_items").await;

    let view = folder(
        "leaves_a_view",
        &[("0001_view", "CREATE VIEW left_view AS SELECT 1 AS one;", "")],
    );
    let result = folder_round_trip(&view).await;
    let expected = "tables left after down: left_view".to_string();
    assert_eq!(result, Err(expected));
}

#[tokio::test]
async fn migrationroundtrip_fails_when_the_schema_after_the_second_up_differs_from_the_first() {
    let random = folder(
        "random",
        &[(
            "0001_random",
            "CREATE TABLE random_ids (id INT AUTO_INCREMENT PRIMARY KEY);
             INSERT INTO random_ids (id) VALUES (FLOOR(RAND() * 1000000000) + 1);",
            "DROP TABLE random_ids;",
        )],
    );
    let error = folder_round_trip(&random)
        .await
        .expect_err("the next id differs");
    assert!(
        error.contains("schema differs after up, down and up"),
        "{error}"
    );
}

/// Two programs can check the same migrations at the same moment. MySQL names the database when a
/// table is missing.
#[tokio::test]
async fn migrationroundtrip_of_each_file_has_its_own_database() {
    let up = "INSERT INTO missing VALUES (1);";
    let folder = folder("names/migrations", &[("0001_missing", up, "")]);
    // From the folder of the modules up to the root, and down to this one.
    let parent = folder.parent().expect("it has a parent").display();
    let module = format!("{}{parent}", "../".repeat(50));

    let mine = database_in(folder_round_trip(&folder).await);
    assert_eq!(database_in(folder_round_trip(&folder).await), mine);
    let other = database_in(other_file::folder_round_trip(&folder).await);
    assert_ne!(mine, other, "two files check the same folder");

    let mine = database_in(migration_round_trip(&module).await);
    assert_eq!(database_in(migration_round_trip(&module).await), mine);
    let other = database_in(other_file::migration_round_trip(&module).await);
    assert_ne!(mine, other, "two files check the same module");
}

/// The database in `Table 'test_0123456789ab.missing' doesn't exist`.
fn database_in(result: Result<(), String>) -> String {
    let error = result.expect_err("the table is missing");
    let (_, name) = error.split_once("'test_").expect("it names the database");
    let (name, _) = name.split_once(".missing'").expect("it names the table");
    name.to_string()
}

#[tokio::test]
async fn reuse_across_files_connects_to_the_containers_named_by_bp_test_instead_of_starting_new_ones()
 {
    let url = std::env::var("BP_TEST_MYSQL_URL").expect("the tests have a MySQL");
    let named = MySqlPool::connect(&url).await.expect("it answers");
    let server = "SELECT @@server_uuid";

    let (first, second) = (start_mysql().await, start_mysql().await);

    let expected = texts(&named, server).await;
    assert_eq!(texts(&first, server).await, expected);
    assert_eq!(texts(&second, server).await, expected);
}

#[tokio::test]
async fn tests_of_a_file_share_one_database() {
    let migrated = "SELECT CONCAT(name, applied_at) FROM schema_migrations";
    let first = file_database(tables()).await;
    let name = first.name.clone();
    let applied = texts(&first.pool, migrated).await;
    assert_eq!(applied.len(), 1);
    run(&first.pool, "INSERT INTO notes (text) VALUES ('mine')").await;
    // A task that outlives its test must not write into the next one.
    let late = first.pool.clone();
    drop(first);
    let refused = late.acquire().await;
    assert!(
        matches!(refused, Err(sqlx::Error::PoolClosed)),
        "{refused:?}"
    );

    let second = file_database(tables()).await;
    assert_eq!(second.name, name);
    assert!(
        texts(&second.pool, "SELECT text FROM notes")
            .await
            .is_empty()
    );
    // The time shows that the migrations did not run again.
    assert_eq!(texts(&second.pool, migrated).await, applied);
}

#[tokio::test]
async fn each_table_is_as_the_migrations_left_it() {
    let rows = "SELECT CONCAT_WS(' ', id, name, shout, whisper) FROM roles
                UNION ALL SELECT CONCAT_WS(' ', id, role_id, name) FROM people
                UNION ALL SELECT CONCAT_WS(' ', `key`, `a b`, HEX(raw)) FROM `order`
                UNION ALL SELECT text FROM notes";
    let expected = [
        "1 Owner OWNER owner",
        "2 Floor FLOOR floor",
        "1 1 Zé 🍋",
        "first {\"n\": 1} 00FF",
    ];
    // Two times: what was written back must come back again.
    for _ in 0..2 {
        let db = file_database(tables()).await;
        assert_eq!(texts(&db.pool, rows).await, expected);
        // Whatever a test does, the next one starts as the first.
        run(
            &db.pool,
            "INSERT INTO notes (text) VALUES ('a'), ('b'); DELETE FROM notes",
        )
        .await;
        run(&db.pool, "INSERT INTO people (role_id) VALUES (2)").await;
        // Emptying the tables may switch the check of the keys off, but not for the test.
        let mut connections = Vec::new();
        for _ in 0..3 {
            let mut connection = db.pool.acquire().await.expect("a connection is free");
            let checks: i64 = sqlx::query_scalar("SELECT @@foreign_key_checks")
                .fetch_one(&mut *connection)
                .await
                .expect("the session answers");
            assert_eq!(checks, 1);
            connections.push(connection);
        }
        drop(connections);
        run(
            &db.pool,
            "INSERT INTO roles (id, name) VALUES (3, 'Kitchen');
             UPDATE roles SET name = 'changed' WHERE id = 1; DELETE FROM `order`",
        )
        .await;
        drop(db);

        let db = file_database(tables()).await;
        run(&db.pool, "INSERT INTO notes (text) VALUES ('first')").await;
        run(&db.pool, "INSERT INTO people (role_id) VALUES (2)").await;
        let ids =
            "SELECT CAST(id AS CHAR) FROM notes UNION ALL SELECT CAST(MAX(id) AS CHAR) FROM people";
        assert_eq!(texts(&db.pool, ids).await, ["1", "2"]);
    }
}

#[tokio::test]
async fn two_files_hold_their_own_rows() {
    let mine = file_database(tables()).await;
    let other = timeout(Duration::from_secs(10), other_file::database(tables()))
        .await
        .expect("the files do not wait for each other");
    assert_ne!(mine.name, other.name);

    run(&mine.pool, "INSERT INTO notes (text) VALUES ('mine')").await;
    run(&other.pool, "INSERT INTO notes (text) VALUES ('other')").await;

    let notes = "SELECT text FROM notes";
    assert_eq!(texts(&mine.pool, notes).await, ["mine"]);
    assert_eq!(texts(&other.pool, notes).await, ["other"]);
}

#[tokio::test]
async fn second_run_makes_no_new_database() {
    if std::env::var_os(CHILD).is_some() {
        let db = child_file::database(tables()).await;
        let notes = texts(&db.pool, "SELECT text FROM notes").await;
        // A table that no migration knows: only a new database loses it.
        let tables = texts(&db.pool, "SHOW TABLES LIKE 'extra'").await;
        run(
            &db.pool,
            "INSERT INTO notes (text) VALUES ('left'); CREATE TABLE extra (id INT)",
        )
        .await;
        println!("child: {} {notes:?} {tables:?}", db.name);
        return;
    }

    let server = start_mysql().await;
    let mut runs = Vec::new();
    for _ in 0..2 {
        let output = run_again("second_run_makes_no_new_database", |child| child);
        assert!(output.status.success(), "{output:?}");
        let text = String::from_utf8_lossy(&output.stdout).into_owned();
        let (_, line) = text.split_once("child: ").expect("the child ran this test");
        let line = line.lines().next().expect("it has a line").to_string();
        let name = line.split(' ').next().expect("it has a name").to_string();
        assert!(line.ends_with(" [] []"), "not empty again: {line}");
        runs.push((databases(&server, &name).await, line));
    }

    assert!(!runs[0].0.is_empty());
    assert_eq!(runs[0], runs[1]);
}

#[test]
fn tests_of_a_file_never_overlap() {
    let running = Arc::<AtomicUsize>::default();
    // As the tests of a program: each has its own thread and its own runtime.
    let tests: Vec<_> = (0..4)
        .map(|_| {
            let running = running.clone();
            thread::spawn(move || {
                block_on(async {
                    let db = file_database(tables()).await;
                    assert_eq!(running.fetch_add(1, Ordering::SeqCst), 0, "two at once");
                    run(&db.pool, "INSERT INTO notes (text) VALUES ('mine')").await;
                    sleep(Duration::from_millis(50)).await;
                    assert_eq!(texts(&db.pool, "SELECT text FROM notes").await, ["mine"]);
                    running.fetch_sub(1, Ordering::SeqCst);
                });
            })
        })
        .collect();
    for test in tests {
        test.join().expect("the test passes");
    }
}

#[test]
fn a_panic_gives_the_database_back() {
    let failed = thread::spawn(|| {
        block_on(async {
            let db = file_database(tables()).await;
            let mut transaction = db.pool.begin().await.expect("the transaction begins");
            sqlx::query("INSERT INTO notes (text) VALUES ('open')")
                .execute(&mut *transaction)
                .await
                .expect("the row is written");
            panic!("this test fails on purpose");
        });
    });
    let text = failed.join().expect_err("the test fails");
    assert_eq!(
        text.downcast_ref::<&str>(),
        Some(&"this test fails on purpose")
    );

    block_on(async {
        let next = timeout(Duration::from_secs(10), file_database(tables())).await;
        let db = next.expect("the database is free again");
        assert!(texts(&db.pool, "SELECT text FROM notes").await.is_empty());
    });
}

/// Without a limit the next test would wait for a year.
#[tokio::test]
async fn an_open_transaction_of_an_old_test_is_named() {
    let server = start_mysql().await;
    let db = locked_file::database(tables()).await;
    let mut transaction = server.begin().await.expect("the transaction begins");
    let read = format!("SELECT * FROM {}.notes", db.name);
    sqlx::query(AssertSqlSafe(read))
        .execute(&mut *transaction)
        .await
        .expect("the table is read");
    drop(db);

    let next = tokio::spawn(locked_file::database(tables()));
    let next = timeout(Duration::from_secs(20), next).await;
    let error = next.expect("it does not hang").err().expect("it fails");
    let panic = error.into_panic();
    let text = panic.downcast_ref::<String>().cloned();
    let text = text.or_else(|| panic.downcast_ref::<&str>().map(ToString::to_string));
    let text = text.expect("the panic has a text");
    assert!(text.contains("open transaction"), "{text}");

    transaction.rollback().await.expect("the table is free");
    locked_file::database(tables()).await;
}

#[tokio::test]
async fn round_trip_names_a_missing_key() {
    let inbox = "CREATE TABLE inbox (id INT PRIMARY KEY, received_at DATETIME(3));";
    let keys = "CREATE TABLE idempotency_keys (id INT PRIMARY KEY, expires_at DATETIME(3));";
    let add_inbox = "CREATE INDEX a ON inbox (received_at);";
    let add_keys = "CREATE INDEX b ON idempotency_keys (expires_at);";
    let no_inbox = "inbox(received_at)";
    let no_keys = "idempotency_keys(expires_at)";
    // The name of the folder, its migration, its down script, and the keys that are missing.
    let rows = [
        ("inbox", inbox.to_string(), vec![no_inbox]),
        ("keys", keys.to_string(), vec![no_keys]),
        ("both", format!("{inbox}{keys}"), vec![no_inbox, no_keys]),
        (
            "one_left",
            format!("{inbox}{keys}{add_inbox}"),
            vec![no_keys],
        ),
        // The clean-up can use a key only when it begins with the column.
        (
            "second_column",
            format!("{inbox}CREATE INDEX a ON inbox (id, received_at);"),
            vec![no_inbox],
        ),
        // A module without the other table, such as identity, is right.
        ("only_inbox", format!("{inbox}{add_inbox}"), vec![]),
        ("only_keys", format!("{keys}{add_keys}"), vec![]),
    ];

    let mut faults = Vec::new();
    for (name, up, missing) in rows {
        let drops = ["inbox", "idempotency_keys"]
            .iter()
            .filter(|table| up.contains(&format!("TABLE {table}")))
            .map(|table| format!("DROP TABLE {table};"))
            .collect::<String>();
        let folder = folder(&format!("key_{name}"), &[("0001_tables", &up, &drops)]);
        let result = folder_round_trip(&folder).await;
        let error = result.clone().err().unwrap_or_default();
        let named: Vec<&str> = [no_inbox, no_keys]
            .into_iter()
            .filter(|key| error.contains(key))
            .collect();
        if named != missing || result.is_ok() != missing.is_empty() {
            faults.push(format!("{name}: {result:?}"));
        }
    }
    // The tables that every module starts with.
    let kernel = folder_round_trip(Path::new(KERNEL_MIGRATIONS)).await;
    assert_eq!(kernel, Ok(()));
    assert!(faults.is_empty(), "{faults:#?}");
}

/// Nobody makes a schema `ordering` on the server of the tests, so only the list is checked.
#[test]
fn tests_refuse_a_server_of_the_bar() {
    let list = |names: &[&str]| -> Vec<String> { names.iter().map(ToString::to_string).collect() };

    let error = refuse_server_of_the_bar(&list(&["mysql", "ordering", "sys"]))
        .expect_err("the server is the one of the bar");
    assert!(error.contains("ordering"), "{error}");

    let of_tests = list(&["mysql", "test_0123456789ab", "ordering_old", "reordering"]);
    assert_eq!(refuse_server_of_the_bar(&of_tests), Ok(()));
    assert_eq!(refuse_server_of_the_bar(&[]), Ok(()));
}

#[test]
fn a_database_is_named_after_its_file() {
    let file = "crates/kernel/tests/db.rs";
    let name = database_name("/work", file, None);
    let digits = name.strip_prefix("test_").expect("it begins with test_");
    assert_eq!(digits.len(), 12, "{name}");
    let is_hex = |letter: char| letter.is_ascii_digit() || ('a'..='f').contains(&letter);
    assert!(digits.chars().all(is_hex), "{name}");
    assert_eq!(database_name("/work", file, None), name);

    let names = BTreeSet::from([
        name,
        database_name("/other", file, None),
        database_name("/work", "crates/testkit/tests/db.rs", None),
        database_name("/work", "crates/kernel/tests/other.rs", None),
        database_name("/work", file, Some("first")),
        database_name("/work", file, Some("second")),
        // The parts do not run together.
        database_name("/work", "crates/kernel/tests/db.rsfirst", None),
        database_name("/workcrates", "/kernel/tests/db.rs", None),
    ]);
    assert_eq!(names.len(), 8, "{names:?}");
}

#[test]
fn without_its_address_a_test_says_what_is_missing() {
    if std::env::var_os(CHILD).is_some() {
        block_on(start_mysql());
        return;
    }
    let output = run_again("without_its_address_a_test_says_what_is_missing", |child| {
        child.env_remove("BP_TEST_MYSQL_URL")
    });
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(text.contains("0 passed; 1 failed"), "{text}");
    assert!(text.contains("BP_TEST_MYSQL_URL"), "{text}");
}

/// Runs one test of this program in a new process.
fn run_again(test: &str, change: impl FnOnce(&mut Command) -> &mut Command) -> Output {
    let mut child = Command::new(std::env::current_exe().expect("the test has a path"));
    child.args([test, "--exact", "--nocapture"]).env(CHILD, "1");
    change(&mut child).output().expect("the program starts")
}

fn block_on<T>(work: impl Future<Output = T>) -> T {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("the runtime starts")
        .block_on(work)
}

/// The folder with `TABLES`. All tests of this program share it, so it is written once.
fn tables() -> &'static Path {
    static FOLDER: OnceLock<PathBuf> = OnceLock::new();
    FOLDER.get_or_init(|| {
        // The child process has its own, so no file changes while another process reads it.
        let name = if std::env::var_os(CHILD).is_some() {
            "tables_child"
        } else {
            "tables"
        };
        folder(name, &[("0001_tables", TABLES, "")])
    })
}

/// A new folder with these migrations: the name, the file and its down script.
fn folder(name: &str, files: &[(&str, &str, &str)]) -> PathBuf {
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("databases")
        .join(name);
    if folder.exists() {
        fs::remove_dir_all(&folder).expect("the old folder goes away");
    }
    fs::create_dir_all(folder.join("down")).expect("the folder is made");
    for (name, up, down) in files {
        fs::write(folder.join(format!("{name}.sql")), up).expect("the file is written");
        fs::write(folder.join(format!("down/{name}.down.sql")), down)
            .expect("the down script is written");
    }
    folder
}

async fn run(pool: &DbPool, statements: &'static str) {
    raw_sql(statements)
        .execute(pool)
        .await
        .expect("the statement runs");
}

async fn texts(pool: &DbPool, query: &'static str) -> Vec<String> {
    sqlx::query_scalar(query)
        .fetch_all(pool)
        .await
        .expect("the query runs")
}

/// The databases whose names begin with this one.
async fn databases(server: &DbPool, name: &str) -> Vec<String> {
    let query = format!(
        "SELECT SCHEMA_NAME FROM information_schema.SCHEMATA
         WHERE LEFT(SCHEMA_NAME, LENGTH('{name}')) = '{name}' ORDER BY SCHEMA_NAME"
    );
    sqlx::query_scalar(AssertSqlSafe(query))
        .fetch_all(server)
        .await
        .expect("the list is read")
}

/// No database of a round trip is left. Only its own test uses this name of a table.
async fn assert_nothing_left(table: &str) {
    let databases: Vec<String> = sqlx::query_scalar(
        "SELECT TABLE_SCHEMA FROM information_schema.TABLES WHERE TABLE_NAME = ?",
    )
    .bind(table)
    .fetch_all(&start_mysql().await)
    .await
    .expect("the list is read");
    assert!(databases.is_empty(), "{databases:?}");
}
