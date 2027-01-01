//! Helpers of the contract tests: the openapi documents as they are written, and the events.
//! Each test file is a program of its own and uses only some of them.
#![allow(dead_code)]

mod events;

use contracts::openapi::{self, Document};
use serde_json::{Value, json};

#[allow(unused_imports)]
pub use events::*;

// The openapi documents

pub fn load(service: &str) -> Document {
    openapi::load(service).unwrap_or_else(|error| panic!("{service}.yaml does not load: {error}"))
}

/// An operation as it is written, with its references.
pub fn operation<'a>(document: &'a Document, method: &str, path: &str) -> &'a Value {
    document.raw["paths"][path]
        .get(method)
        .unwrap_or_else(|| panic!("{method} {path} is missing from the document"))
}

pub fn operation_named<'a>(document: &'a Document, id: &str) -> &'a Value {
    let operations = document.operations();
    let found = operations
        .iter()
        .find(|operation| operation.operation_id.as_deref() == Some(id))
        .unwrap_or_else(|| panic!("{id} is missing from the document"));
    operation(document, &found.method, &found.path)
}

pub fn schema<'a>(document: &'a Document, name: &str) -> &'a Value {
    document.raw["components"]["schemas"]
        .get(name)
        .unwrap_or_else(|| panic!("the schema {name} is missing from the document"))
}

pub fn schema_reference(name: &str) -> Value {
    json!({ "$ref": format!("#/components/schemas/{name}") })
}

/// The schema of the JSON body that an operation answers with a status. It is null when there is none.
pub fn answer_schema<'a>(operation: &'a Value, status: &str) -> &'a Value {
    &operation["responses"][status]["content"]["application/json"]["schema"]
}

/// The schema of the JSON body that an operation takes. It is null when there is none.
pub fn request_schema(operation: &Value) -> &Value {
    &operation["requestBody"]["content"]["application/json"]["schema"]
}

/// The value itself, or what it points to when it is a reference.
pub fn follow<'a>(document: &'a Document, value: &'a Value) -> &'a Value {
    let Some(reference) = value["$ref"].as_str() else {
        return value;
    };
    document
        .raw
        .pointer(reference.trim_start_matches('#'))
        .unwrap_or_else(|| panic!("{reference} points to nothing in the document"))
}

/// True when a text fits the `pattern` of a schema. The other rules of the schema do not count.
pub fn fits_pattern(schema: &Value, text: &str) -> bool {
    let pattern = schema["pattern"].as_str().expect("there is a pattern");
    jsonschema::is_valid(&json!({ "pattern": pattern }), &json!(text))
}

/// The statuses that an operation declares, sorted.
pub fn statuses(operation: &Value) -> Vec<&str> {
    keys(&operation["responses"])
}

/// The keys of an object, sorted.
pub fn keys(object: &Value) -> Vec<&str> {
    let mut keys: Vec<&str> = object.as_object().map_or(Vec::new(), |object| {
        object.keys().map(String::as_str).collect()
    });
    keys.sort_unstable();
    keys
}

/// The texts of a list, sorted.
pub fn sorted_texts(list: &Value) -> Vec<&str> {
    let mut texts = texts(list);
    texts.sort_unstable();
    texts
}

/// The texts of a list, in the order of the document.
pub fn texts(list: &Value) -> Vec<&str> {
    let items = list.as_array().into_iter().flatten();
    items.filter_map(Value::as_str).collect()
}

/// One "query:limit" for each parameter, in the order of the document.
pub fn parameters(operation: &Value) -> Vec<String> {
    let parameters = operation["parameters"].as_array().into_iter().flatten();
    parameters
        .map(|parameter| {
            let text = |key: &str| parameter[key].as_str().unwrap_or("nothing");
            format!("{}:{}", text("in"), text("name"))
        })
        .collect()
}

/// The parameter of an operation with a name. It is null when there is none.
pub fn parameter<'a>(operation: &'a Value, name: &str) -> &'a Value {
    let mut parameters = operation["parameters"].as_array().into_iter().flatten();
    parameters
        .find(|parameter| parameter["name"] == name)
        .unwrap_or(&Value::Null)
}

/// The second number of the version of a document: 11 for 0.11.0.
pub fn minor_version(document: &Document) -> u32 {
    let version = document.raw["info"]["version"].as_str();
    version
        .and_then(|version| version.split('.').nth(1)?.parse().ok())
        .expect("the document has a version such as 0.11.0")
}

pub fn assert_no_skeleton(operation: &Value, what: &str) {
    assert_eq!(operation.get("x-skeleton"), None, "{what} is a skeleton");
}

pub fn assert_has_all(found: &[&str], wanted: &[&str], what: &str) {
    for name in wanted {
        assert!(found.contains(name), "{what}: {name} is not in {found:?}");
    }
}

pub fn assert_needs_idempotency_key(operation: &Value, what: &str) {
    let reference = json!({ "$ref": "#/components/parameters/IdempotencyKey" });
    let parameters = operation["parameters"].as_array();
    assert!(
        parameters.is_some_and(|parameters| parameters.contains(&reference)),
        "{what} takes no Idempotency-Key"
    );
}
