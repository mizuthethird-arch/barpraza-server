//! Helpers of the contract tests: the openapi documents as they are written, the events
//! and the values of the ports.
//! Each test file is a program of its own and uses only some of them.
#![allow(dead_code)]

mod events;
mod ports;

use contracts::openapi::{self, Document};
use serde_json::{Value, json};

#[allow(unused_imports)]
pub use events::*;
#[allow(unused_imports)]
pub use ports::*;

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

/// An operation by its method and path in one value.
pub fn route<'a>(document: &'a Document, (method, path): (&str, &str)) -> &'a Value {
    operation(document, method, path)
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

/// The schema at a path such as "BundleWrite.courses.options". A list on the way stands for its
/// items, and a reference for its target.
pub fn at<'a>(document: &'a Document, path: &str) -> &'a Value {
    let mut names = path.split('.');
    let first = schema(document, names.next().unwrap_or_default());
    names.fold(follow(document, first), |parent, name| {
        let field = items_of(document, parent)["properties"].get(name);
        let field = field.unwrap_or_else(|| panic!("{path}: there is no {name}"));
        follow(document, field)
    })
}

/// The items of the list at a path. A name alone, such as "MenuItem", is the schema itself.
pub fn item_at<'a>(document: &'a Document, path: &str) -> &'a Value {
    let found = at(document, path);
    let kind = &found["type"];
    let is_list = kind == "array" || *kind == json!(["array", "null"]);
    assert!(is_list || !path.contains('.'), "{path} is no list: {kind}");
    items_of(document, found)
}

fn items_of<'a>(document: &'a Document, schema: &'a Value) -> &'a Value {
    let items = schema.get("items");
    items.map_or(schema, |items| follow(document, items))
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

/// The texts of a list, in the order of the document. A missing list has none.
/// An item that is no text stops the test: left out, nobody would see the fault.
pub fn texts(list: &Value) -> Vec<&str> {
    if list.is_null() {
        return Vec::new();
    }
    let text = |item| Value::as_str(item).unwrap_or_else(|| panic!("{item} is no text in {list}"));
    let items = list.as_array();
    let items = items.unwrap_or_else(|| panic!("{list} is no list"));
    items.iter().map(text).collect()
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

/// The same, also when the operation names its parameter by a reference.
pub fn followed_parameter<'a>(
    document: &'a Document,
    operation: &'a Value,
    name: &str,
) -> &'a Value {
    let parameters = operation["parameters"].as_array().into_iter().flatten();
    parameters
        .map(|parameter| follow(document, parameter))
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

pub fn assert_takes_from_path(operation: &Value, name: &str, what: &str) {
    assert_includes(
        parameter(operation, name),
        &json!({ "name": name, "in": "path", "required": true }),
        what,
    );
}

/// The operation is built and only `access` may call it.
pub fn assert_access(operation: &Value, access: &str, what: &str) {
    assert_no_skeleton(operation, what);
    assert_eq!(operation["x-access"], access, "{what}");
}

/// The name, the access and exactly these statuses, sorted.
pub fn assert_specified(operation: &Value, id: &str, access: &str, wanted: &[&str]) {
    assert_eq!(operation["operationId"], id);
    assert_access(operation, access, id);
    assert_eq!(statuses(operation), wanted, "{id}");
}

/// Each row is a service, a method, a path, its access and the schema of its good answer.
/// The schema takes no unknown field.
pub fn assert_routes_answer(rows: &[[&str; 5]]) {
    for [service, method, path, access, answer] in rows {
        let document = load(service);
        let what = format!("{service} {method} {path}");
        let operation = operation(&document, method, path);
        assert_access(operation, access, &what);
        let status = match operation["responses"].get("200") {
            Some(_) => "200",
            None => "201",
        };
        assert_answers(operation, &[status], answer);
        assert_closed(schema(&document, answer), &what);
    }
}

/// The JSON body that an operation answers with each of these statuses is the schema with this name.
pub fn assert_answers(operation: &Value, statuses: &[&str], name: &str) {
    let id = &operation["operationId"];
    for status in statuses {
        let found = answer_schema(operation, status);
        assert_eq!(*found, schema_reference(name), "{id} {status}");
    }
}

/// The JSON body that an operation takes is the schema with this name.
pub fn assert_takes(operation: &Value, name: &str) {
    let id = &operation["operationId"];
    assert_eq!(*request_schema(operation), schema_reference(name), "{id}");
}

/// The schema is a reference to the schema with this name.
pub fn assert_refers_to(schema: &Value, name: &str, what: &str) {
    let wanted = schema_reference(name);
    assert_eq!(schema["$ref"], wanted["$ref"], "{what}");
}

/// The schema takes no unknown field.
pub fn assert_closed(schema: &Value, what: &str) {
    assert_eq!(schema["additionalProperties"], false, "{what}");
}

/// The schema has these fields, in any order, and each one is required.
pub fn assert_fields(schema: &Value, wanted: &[&str], what: &str) {
    let mut wanted = wanted.to_vec();
    wanted.sort_unstable();
    assert_eq!(keys(&schema["properties"]), wanted, "{what}");
    assert_eq!(sorted_texts(&schema["required"]), wanted, "{what}");
}

/// The schema requires some fields, and this one is not among them.
pub fn assert_optional(schema: &Value, field: &str, what: &str) {
    let required = texts(&schema["required"]);
    assert!(!required.is_empty(), "{what} requires nothing");
    assert!(!required.contains(&field), "{what} requires {field}");
}

/// The fields of `assert_fields`, and no unknown one.
pub fn assert_exact_fields(schema: &Value, wanted: &[&str], what: &str) {
    assert_fields(schema, wanted, what);
    assert_closed(schema, what);
}

/// Each key of `wanted` has the same value in `found`, which may have more keys.
pub fn assert_includes(found: &Value, wanted: &Value, what: &str) {
    let Some(wanted_fields) = wanted.as_object() else {
        assert_eq!(found, wanted, "{what}");
        return;
    };
    for (key, value) in wanted_fields {
        assert_includes(&found[key], value, &format!("{what}, {key}"));
    }
}
