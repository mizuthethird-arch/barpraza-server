//! The loader of the openapi documents: references, repeated anchors, operations, answers and the folder.

use std::path::Path;
use std::process::Command;
use std::{env, fs};

use contracts::openapi::{self, Document, Operation};
use serde_json::{Value, json};

const WITH_REFERENCES: &str = r##"
paths:
  /rooms/{id}:
    get:
      operationId: getRoom
      x-access: pub
      responses:
        "200":
          $ref: "#/components/responses/Room"
components:
  responses:
    Room:
      description: The room.
      content:
        application/json:
          schema:
            $ref: "#/components/schemas/Room"
  schemas:
    Room:
      type: object
      properties:
        id:
          type: string
"##;

const WITH_REPEATED_ANCHORS: &str = "
first: &a1
  type: string
first_again: *a1
second: &a1
  type: integer
second_again: *a1
";

const WITH_OPERATIONS: &str = r#"
paths:
  /rooms:
    get:
      operationId: getRooms
      x-access: pub
      responses:
        "200":
          description: The rooms.
    post:
      operationId: postRooms
      x-access: admin:rooms.manage
      x-skeleton: true
      responses:
        "201":
          description: The new room.
        "409":
          description: The name is taken.
  /rooms/{id}:
    parameters:
      - name: id
        in: path
        required: true
        schema:
          type: string
    delete:
      x-access: auth
      responses:
        "204":
          description: The room is gone.
"#;

const WITH_ONE_OPERATION: &str = r#"
paths:
  /only-here:
    get:
      operationId: getOnlyHere
      x-access: sys
      responses:
        "200":
          description: Fine.
"#;

const WITH_NULLABLE: &str = r#"
paths:
  /guest:
    get:
      responses:
        "200":
          description: The guest.
          content:
            application/json:
              schema:
                type: object
                properties:
                  name:
                    type: string
                  note:
                    type: string
                    nullable: true
"#;

#[test]
fn loader_resolves_references() {
    let document = parse(WITH_REFERENCES);
    let answer = "/paths/~1rooms~1{id}/get/responses/200";
    let schema = "/content/application~1json/schema";

    // The answer is a reference, and its schema is one too.
    assert_eq!(
        document.resolved.pointer(&format!("{answer}{schema}")),
        Some(&json!({ "type": "object", "properties": { "id": { "type": "string" } } }))
    );
    assert_eq!(
        document.raw.pointer(answer),
        Some(&json!({ "$ref": "#/components/responses/Room" })),
        "the document as it is written keeps its references"
    );
}

#[test]
fn loader_accepts_repeated_anchors() {
    // The later anchor counts from there on.
    let expected = json!({
        "first": { "type": "string" },
        "first_again": { "type": "string" },
        "second": { "type": "integer" },
        "second_again": { "type": "integer" },
    });
    assert_eq!(parse(WITH_REPEATED_ANCHORS).raw, expected);

    // staffing.yaml uses a1 for the parameters of a path and later for a time.
    let staffing = load("staffing");
    assert_eq!(
        staffing
            .raw
            .pointer("/paths/~1tips~1pools~1{id}~1close/post/parameters/0/name"),
        Some(&Value::from("id"))
    );
    assert_eq!(
        staffing
            .raw
            .pointer("/components/schemas/ShiftInput/properties/ends_at"),
        Some(&json!({ "type": "string", "format": "date-time" }))
    );
}

#[test]
fn loader_lists_operations_with_access() {
    let operations = parse(WITH_OPERATIONS).operations();
    assert_eq!(
        lines(&operations),
        [
            "delete /rooms/{id} | no id | auth | 204",
            "get /rooms | getRooms | pub | 200",
            "post /rooms | postRooms | admin:rooms.manage | 201 409",
        ]
    );
}

#[test]
fn loader_names_the_missing_file() {
    let error = openapi::load("nobody").expect_err("there is no document of nobody");
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("openapi/nobody.yaml");
    assert!(
        error.to_string().contains(&path.display().to_string()),
        "the error does not name {}: {error}",
        path.display()
    );
}

/// The test runs itself again in a child process, because CONTRACTS_DIR belongs to a whole process.
#[test]
fn loader_reads_another_folder() {
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join("other_contracts");
    let is_child = env::var_os("CONTRACTS_DIR").is_some_and(|value| value == folder.as_os_str());
    if is_child {
        let operations = openapi::operations("staffing").expect("the other staffing.yaml loads");
        assert_eq!(
            lines(&operations),
            ["get /only-here | getOnlyHere | sys | 200"]
        );
        return;
    }

    fs::create_dir_all(folder.join("openapi")).expect("the other folder can be made");
    fs::write(folder.join("openapi/staffing.yaml"), WITH_ONE_OPERATION)
        .expect("the other staffing.yaml can be written");

    let child = Command::new(env::current_exe().expect("the test has a path"))
        .args(["--exact", "loader_reads_another_folder", "--nocapture"])
        .env("CONTRACTS_DIR", &folder)
        .output()
        .expect("the test starts again");
    let output = String::from_utf8_lossy(&child.stdout);
    let problem = String::from_utf8_lossy(&child.stderr);
    assert!(
        output.contains("1 passed"),
        "with CONTRACTS_DIR set to another folder:\n{problem}"
    );
}

/// With x defined twice, a text that only looks like an anchor or an alias stays as it is written.
#[test]
fn loader_keeps_texts_that_look_like_anchors() {
    let rows = [
        ("plain", "salt - *x - &x pepper", "salt - *x - &x pepper"),
        ("double quotes", r#""key: *x - &x""#, "key: *x - &x"),
        ("single quotes", "'key: &x - *x'", "key: &x - *x"),
        ("literal block", "|-\n  key: *x\n  - &x", "key: *x\n- &x"),
        ("folded block", ">-\n  key: *x\n  or: &x", "key: *x or: &x"),
    ];
    for (name, written, expected) in rows {
        let text = format!("a: &x 1\nb: &x 2\ntext: {written}\n");
        assert_eq!(value_in(&text, "text"), Ok(json!(expected)), "{name}");
    }
}

#[test]
fn loader_finds_the_later_anchor_wherever_the_alias_stands() {
    let twice = "a: &x 1\nb: &x 2\n";
    let rows = [
        ("a list in brackets", "c: [*x, *x]", json!([2, 2])),
        ("an object in braces", "c: {k: *x}", json!({ "k": 2 })),
        ("a list with dashes", "c:\n  - *x", json!([2])),
        ("a line of its own", "c:\n  *x", json!(2)),
        ("after a comment", "# d: &x 3\nc: *x # e: &x 4", json!(2)),
        ("both in brackets", "c: [&x 3, &x 4, *x]", json!([3, 4, 4])),
    ];
    for (name, written, expected) in rows {
        let text = format!("{twice}{written}\n");
        assert_eq!(value_in(&text, "c"), Ok(expected), "{name}");
    }
}

#[test]
fn loader_keeps_the_first_anchor_until_the_second() {
    let text = "a: &x 1\nb: [*x]\nc: &x 2\nd: [*x]\n";
    assert_eq!(value_in(text, "b"), Ok(json!([1])));
    assert_eq!(value_in(text, "d"), Ok(json!([2])));
}

#[test]
fn loader_refuses_an_empty_document() {
    for text in ["", "\n", "# only a comment\n", "---\n"] {
        assert!(Document::parse(text).is_err(), "{text:?} is accepted");
    }
}

#[test]
fn loader_refuses_references_without_a_target_in_the_file() {
    let rows = [
        ("itself", r##"a: { $ref: "#/a" }"##),
        (
            "a circle of two",
            r##"{ a: { $ref: "#/b" }, b: { $ref: "#/a" } }"##,
        ),
        (
            "a circle through a property",
            r##"a: { properties: { parent: { $ref: "#/a" } } }"##,
        ),
        ("nothing", r##"a: { $ref: "#/nothing" }"##),
        (
            "a file",
            r#"{ a: { $ref: "other.yaml#/b" }, b: { type: string } }"#,
        ),
        (
            "a URL",
            r#"{ a: { $ref: "https://example.com/a.yaml#/b" }, b: { type: string } }"#,
        ),
    ];
    for (name, text) in rows {
        let result = Document::parse(text);
        assert!(result.is_err(), "a reference to {name} is accepted");
    }
}

#[test]
fn loader_keeps_the_keys_beside_a_reference() {
    let document = parse(
        r##"
a:
  $ref: "#/b"
  description: of a
  title: only in a
b:
  type: string
  description: of b
"##,
    );
    assert_eq!(
        document.resolved["a"],
        json!({ "type": "string", "description": "of a", "title": "only in a" })
    );
}

#[test]
fn loader_gives_the_schema_of_an_answer() {
    let document = parse(WITH_REFERENCES);
    let operations = document.operations();
    assert_eq!(
        document.schema_of(&operations[0], "200"),
        Some(json!({ "type": "object", "properties": { "id": { "type": "string" } } }))
    );
    assert_eq!(document.schema_of(&operations[0], "404"), None);
}

#[test]
fn loader_lets_a_nullable_field_be_null() {
    let document = parse(WITH_NULLABLE);
    let operations = document.operations();
    let schema = document
        .schema_of(&operations[0], "200")
        .expect("the answer has a schema");

    let rows = [
        (json!({ "name": "Ana", "note": "x" }), true),
        (json!({ "name": "Ana", "note": null }), true),
        (json!({ "name": "Ana", "note": 1 }), false),
        (json!({ "name": null, "note": "x" }), false),
    ];
    for (body, is_valid) in rows {
        assert_eq!(jsonschema::is_valid(&schema, &body), is_valid, "{body}");
    }
}

// Helpers

fn parse(text: &str) -> Document {
    Document::parse(text).expect("the text is a valid document")
}

/// The value of one key of the document, or why the document does not load.
fn value_in(text: &str, key: &str) -> Result<Value, String> {
    let document = Document::parse(text).map_err(|error| error.to_string())?;
    Ok(document.raw[key].clone())
}

fn load(service: &str) -> Document {
    openapi::load(service).expect("the document of the service loads")
}

/// One line for each operation, in alphabetical order.
fn lines(operations: &[Operation]) -> Vec<String> {
    let mut lines: Vec<String> = operations.iter().map(line).collect();
    lines.sort();
    lines
}

fn line(operation: &Operation) -> String {
    let id = operation.operation_id.as_deref().unwrap_or("no id");
    let access = operation.access.as_deref().unwrap_or("no access");
    let mut statuses = operation.statuses.clone();
    statuses.sort();
    format!(
        "{} {} | {id} | {access} | {}",
        operation.method,
        operation.path,
        statuses.join(" ")
    )
}
