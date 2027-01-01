//! Rules of the runner that the original has no case for.

use std::fs;
use std::io::ErrorKind;

use kernel::migrate::MigrateError;

use crate::common::texts;
use crate::tools::setup;

#[tokio::test]
async fn all_checksums_are_compared_before_the_first_statement() {
    let setup = setup(file!(), "all_checksums").await;
    setup.write("0002_b.sql", "CREATE TABLE b (id INT);");
    setup.up().await.expect("the first run");
    setup.write("0001_a.sql", "CREATE TABLE a (id INT);");
    setup.write("0002_b.sql", "CREATE TABLE b (id BIGINT);");

    let error = setup.up().await.expect_err("the second file changed");

    assert!(matches!(error, MigrateError::Changed(_)), "{error:?}");
    assert_eq!(setup.tables().await, ["b"]);
}

#[tokio::test]
async fn an_applied_file_that_is_gone_is_no_error() {
    let setup = setup(file!(), "an_applied_file_is_gone").await;
    setup.write("0001_a.sql", "CREATE TABLE a (id INT);");
    setup.up().await.expect("the first run");
    fs::remove_file(setup.folder.join("0001_a.sql")).expect("the file is removed");
    setup.write("0002_b.sql", "CREATE TABLE b (id INT);");

    assert_eq!(setup.up().await.expect("up runs"), ["0002_b.sql"]);
}

#[tokio::test]
async fn a_failing_statement_stops_the_run_and_names_its_place() {
    let setup = setup(file!(), "a_failing_statement").await;
    setup.write("0001_a.sql", "CREATE TABLE a (id INT);");
    setup.write(
        "0002_b.sql",
        "CREATE TABLE b (id INT);\nCREATE TABLE a (id INT);",
    );
    setup.write("0003_c.sql", "CREATE TABLE c (id INT);");

    let error = setup.up().await.expect_err("the table is there already");

    assert_statement(&error, "0002_b.sql", 2, "mysql 1050");
    assert_eq!(setup.ledger().await, ["0001_a.sql"]);
    assert_eq!(setup.tables().await, ["a", "b"]);
}

#[tokio::test]
async fn a_failing_down_script_keeps_its_migration_in_the_ledger() {
    let setup = setup(file!(), "a_failing_down_script").await;
    setup.write("0001_a.sql", "CREATE TABLE a (id INT);");
    setup.write("down/0001_a.down.sql", "DROP TABLE no_such_table;");
    setup.up().await.expect("up runs");

    let error = setup.down(1).await.expect_err("there is no such table");

    assert_statement(&error, "0001_a.down.sql", 1, "mysql 1051");
    assert_eq!(setup.ledger().await, ["0001_a.sql"]);
}

/// The text of these errors can hold a row: a double key and wrong values.
#[tokio::test]
async fn an_error_shows_no_value_of_a_row() {
    let setup = setup(file!(), "an_error_shows_no_value").await;
    setup.write(
        "0001_a.sql",
        "CREATE TABLE a (email VARCHAR(50) PRIMARY KEY, day DATE, age INT);
         INSERT INTO a (email) VALUES ('anna@example.com');",
    );
    setup.up().await.expect("up runs");
    let rows = [
        ("INSERT INTO a (email) VALUES ('anna@example.com')", 1062),
        (
            "INSERT INTO a (email, day) VALUES ('b', 'anna@example.com')",
            1292,
        ),
        (
            "INSERT INTO a (email, age) VALUES ('c', 'anna@example.com')",
            1366,
        ),
    ];

    for (statement, code) in rows {
        setup.write("0002_b.sql", statement);
        let error = setup.up().await.expect_err("the row is refused");
        assert_statement(&error, "0002_b.sql", 1, &format!("mysql {code}"));
        let shown = format!("{error} {error:?}");
        assert!(!shown.contains("anna"), "{shown}");
    }
}

#[tokio::test]
async fn a_file_that_is_not_utf_8_is_an_error() {
    let setup = setup(file!(), "not_utf_8").await;
    setup.write("0001_a.sql", b"CREATE TABLE a (id INT COMMENT 'caf\xe9');");

    let error = setup.up().await.expect_err("the file is not UTF-8");

    let MigrateError::Read { path, source } = &error else {
        panic!("another error: {error:?}");
    };
    assert_eq!(path, &setup.folder.join("0001_a.sql"));
    assert_eq!(source.kind(), ErrorKind::InvalidData);
    assert!(setup.tables().await.is_empty());
}

#[tokio::test]
async fn a_folder_that_is_not_there_is_an_error() {
    let mut setup = setup(file!(), "no_folder").await;
    setup.folder.push("no_such_folder");

    let error = setup.up().await.expect_err("there is no folder");

    assert!(
        matches!(&error, MigrateError::Read { path, .. } if *path == setup.folder),
        "{error:?}"
    );
}

/// Lines that begin with `--` fall out, also inside a text. Then each `;` is a cut.
#[tokio::test]
async fn a_file_is_cut_as_the_original_cuts_it() {
    let setup = setup(file!(), "a_file_is_cut").await;
    setup.write(
        "0001_a.sql",
        "-- one; two\r\n  -- three;\r\nCREATE TABLE a (note TEXT);\r\n;;\r\n\
         INSERT INTO a VALUES ('x -- y');\r\nINSERT INTO a VALUES ('line\n-- gone;\nend');",
    );
    setup.up().await.expect("up runs");
    let notes = texts(&setup.pool, "SELECT note FROM a ORDER BY note").await;
    assert_eq!(notes, ["line\nend", "x -- y"]);

    // A `;` inside a text cuts too, and so does one in a comment behind a statement.
    let rows = [
        (
            "CREATE TABLE b (note TEXT);\nINSERT INTO b VALUES ('x;y');",
            2,
        ),
        ("CREATE TABLE c (id INT); -- one; two", 3),
    ];
    for (content, broken) in rows {
        setup.write("0002_b.sql", content);
        let error = setup.up().await.expect_err("one statement is broken");
        assert_statement(&error, "0002_b.sql", broken, "mysql 1064");
    }
}

/// MySQL takes a trigger only as plain text, not as a prepared statement.
#[tokio::test]
async fn a_statement_that_cannot_be_prepared_runs_too() {
    let setup = setup(file!(), "cannot_be_prepared").await;
    setup.write(
        "0001_a.sql",
        "CREATE TABLE a (id INT);
         CREATE TRIGGER one BEFORE INSERT ON a FOR EACH ROW SET NEW.id = 1;",
    );

    assert_eq!(setup.up().await.expect("up runs"), ["0001_a.sql"]);
}

fn assert_statement(error: &MigrateError, file: &str, number: usize, code: &str) {
    let MigrateError::Statement {
        file: found_file,
        number: found_number,
        cause,
    } = error
    else {
        panic!("another error: {error:?}");
    };
    assert_eq!((found_file.as_str(), *found_number), (file, number));
    assert!(cause.starts_with(code), "{cause}");
    let text = error.to_string();
    for part in [file, &number.to_string(), code] {
        assert!(text.contains(part), "{part} is missing: {text}");
    }
}
