//! Helpers of the api_*.rs tests: the openapi documents as they are written, and the events.
//! Each test file is a program of its own and uses only some of them.
#![allow(dead_code)]

use std::path::Path;
use std::process::Command;
use std::{env, fs};

use contracts::events::{self, EventEnvelope, EventError};
use contracts::openapi::{self, Document};
use serde_json::{Value, json};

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

// Events

pub fn asyncapi() -> Value {
    events::asyncapi().expect("asyncapi.yaml loads")
}

pub fn event(event_type: &str, producer: &str, data: &Value) -> Value {
    json!({
        "id": "0b8f9d4e-5a52-4f0e-9c52-0f4f5f0a1b2c",
        "type": event_type,
        "occurred_at": "2026-12-21T12:00:00.000Z",
        "producer": producer,
        "venue_id": "venue-1",
        "data": data,
    })
}

pub fn accept(event_type: &str, event: &Value, what: &str) -> EventEnvelope {
    events::parse(event_type, event)
        .unwrap_or_else(|error| panic!("{event_type}, {what}: not accepted: {error}\n{event}"))
}

/// The contract itself must refuse the event. An unknown type or an unreadable asyncapi.yaml is no refusal.
pub fn assert_refused(event_type: &str, event: &Value, what: &str) {
    let result = events::parse(event_type, event);
    assert!(
        matches!(result, Err(EventError::Refused { .. })),
        "{event_type}, {what}: expected a refusal, got {result:?}"
    );
}

/// A name of the payment provider is no event of the bus.
pub fn assert_no_event(name: &str) {
    let result = events::parse(name, &event(name, "payments", &json!({})));
    assert!(
        matches!(result, Err(EventError::UnknownType(_))),
        "{name}: expected an unknown type, got {result:?}"
    );
}

/// An event with every field that asyncapi.yaml declares.
/// The lists name places inside of its data, such as items/0/qty.
pub struct Sample {
    pub event_type: &'static str,
    pub producer: &'static str,
    pub data: Value,
    /// The contract requires these fields. Every other one may be missing.
    pub required: &'static [&'static str],
    /// These fields may be null. No other one may.
    pub nullable: &'static [&'static str],
    /// These numbers may not be below zero. Every other one may.
    pub not_negative: &'static [&'static str],
}

impl Sample {
    fn event(&self) -> Value {
        event(self.event_type, self.producer, &self.data)
    }

    /// What is wrong when the contract does not accept or refuse the event as it should.
    fn fault(&self, event: &Value, is_allowed: bool, what: &str) -> Option<String> {
        let problem = match (events::parse(self.event_type, event), is_allowed) {
            (Ok(accepted), true) if json!(accepted) == *event => return None,
            (Err(EventError::Refused { .. }), false) => return None,
            (Ok(_), true) => "it comes back changed".to_string(),
            (Ok(_), false) => "it is accepted".to_string(),
            (Err(error), _) => error.to_string(),
        };
        Some(format!("{}, {what}: {problem}", self.event_type))
    }

    /// The fields of the envelope are all required.
    fn requires(&self, field: &str) -> bool {
        in_data(field).is_none_or(|place| self.required.contains(&place))
    }

    fn with_required_fields_only(&self) -> Value {
        let full = self.event();
        let mut fields = fields_in(&full, "");
        fields.retain(|field| !self.requires(field));
        fields
            .iter()
            .fold(full, |event, field| without_field(&event, field))
    }
}

/// Changes each full event in one place at a time. The contract accepts or refuses each change.
pub fn assert_events_follow_the_contract(samples: &[Sample]) {
    assert_no_faults(samples.iter().flat_map(contract_faults).collect());
}

fn assert_no_faults(faults: Vec<String>) {
    assert!(
        faults.is_empty(),
        "{} faults:\n{}",
        faults.len(),
        faults.join("\n")
    );
}

fn contract_faults(sample: &Sample) -> Vec<String> {
    let full = sample.event();
    // Without a full event that is accepted, a refusal of a changed one says nothing.
    if let Some(fault) = sample.fault(&full, true, "every field") {
        return vec![fault];
    }

    let mut faults = Vec::new();
    let mut check = |event: &Value, is_allowed: bool, what: &str| {
        faults.extend(sample.fault(event, is_allowed, what));
    };
    let required_only = sample.with_required_fields_only();
    check(&required_only, true, "only the required fields");
    let other_producer = with_value(&full, "/producer", json!("intel"));
    check(&other_producer, false, "produced by intel");
    let other_type = with_value(&full, "/type", json!("order.lost"));
    check(&other_type, false, "with another type");

    for object in objects_in(&full["data"], "/data") {
        let unknown = with_unknown_field(&full, &object);
        check(&unknown, false, &format!("unknown field in {object}"));
    }
    for field in fields_in(&full, "") {
        let missing = without_field(&full, &field);
        let is_optional = !sample.requires(&field);
        check(&missing, is_optional, &format!("without {field}"));

        let null = with_value(&full, &field, Value::Null);
        let is_nullable = in_data(&field).is_some_and(|place| sample.nullable.contains(&place));
        check(&null, is_nullable, &format!("{field} is null"));
    }
    for field in numbers_in(&full) {
        let may_be_negative =
            !in_data(&field).is_some_and(|place| sample.not_negative.contains(&place));
        let rows = [
            (json!(1250.5), false),
            (json!(1250.0), false),
            (json!(5_000_000_000_i64), true),
            (json!(-1), may_be_negative),
        ];
        for (number, is_allowed) in rows {
            let changed = with_value(&full, &field, number.clone());
            check(&changed, is_allowed, &format!("{field} is {number}"));
        }
    }
    faults
}

/// The schema of asyncapi.yaml refuses a bad body before the struct sees it.
/// Here the schemas accept every body, so only the struct is left to refuse.
/// The test `name` runs itself again in a child process, because CONTRACTS_DIR belongs to a whole process.
pub fn assert_structs_refuse_by_themselves(name: &str, samples: &[Sample]) {
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    let is_child = env::var_os("CONTRACTS_DIR").is_some_and(|value| value == folder.as_os_str());
    if is_child {
        assert_no_faults(samples.iter().flat_map(struct_faults).collect());
        return;
    }

    fs::create_dir_all(&folder).expect("the other folder can be made");
    fs::write(folder.join("asyncapi.yaml"), open_asyncapi())
        .expect("the other asyncapi.yaml can be written");
    let child = Command::new(env::current_exe().expect("the test has a path"))
        .args(["--exact", name, "--nocapture"])
        .env("CONTRACTS_DIR", &folder)
        .output()
        .expect("the test starts again");
    let output = String::from_utf8_lossy(&child.stdout);
    let problem = String::from_utf8_lossy(&child.stderr);
    assert!(
        output.contains("1 passed"),
        "with schemas that accept every body:\n{problem}"
    );
}

/// asyncapi.yaml with the same messages, but each one accepts any object. JSON is YAML too.
fn open_asyncapi() -> String {
    let mut document = asyncapi();
    let messages = document["components"]["messages"]
        .as_object_mut()
        .expect("asyncapi.yaml has messages");
    for message in messages.values_mut() {
        message["payload"] = json!({ "type": "object" });
    }
    document.to_string()
}

fn struct_faults(sample: &Sample) -> Vec<String> {
    let full = sample.event();
    if let Some(fault) = sample.fault(&full, true, "every field") {
        return vec![fault];
    }

    let mut faults = Vec::new();
    let mut check_refused = |event: &Value, what: &str| {
        faults.extend(sample.fault(event, false, what));
    };
    for object in objects_in(&full["data"], "/data") {
        let unknown = with_unknown_field(&full, &object);
        check_refused(&unknown, &format!("unknown field in {object}"));
    }
    for field in fields_in(&full["data"], "/data") {
        let wrong_type = with_value(&full, &field, json!({}));
        check_refused(&wrong_type, &format!("{field} is an object"));

        // An Option stands only where the contract allows null or no field.
        let is_nullable = in_data(&field).is_some_and(|place| sample.nullable.contains(&place));
        if sample.requires(&field) && !is_nullable {
            let missing = without_field(&full, &field);
            check_refused(&missing, &format!("without {field}"));
        }
    }
    for field in numbers_in(&full) {
        let decimal = with_value(&full, &field, json!(1250.5));
        check_refused(&decimal, &format!("{field} is 1250.5"));
    }
    faults
}

// Places in an event, as JSON pointers

/// The place of a field inside of data: items/0/qty for /data/items/0/qty. The envelope has none.
fn in_data(field: &str) -> Option<&str> {
    field.strip_prefix("/data/")
}

/// Every object in a value, also inside of lists. The value itself stands at `place`.
fn objects_in(value: &Value, place: &str) -> Vec<String> {
    let mut objects = Vec::new();
    if value.is_object() {
        objects.push(place.to_string());
    }
    for (inner_place, inner) in inside(value, place) {
        objects.extend(objects_in(inner, &inner_place));
    }
    objects
}

/// Every field of every object in a value.
fn fields_in(value: &Value, place: &str) -> Vec<String> {
    let mut fields = Vec::new();
    for (inner_place, inner) in inside(value, place) {
        fields.extend(fields_in(inner, &inner_place));
        if value.is_object() {
            fields.push(inner_place);
        }
    }
    fields
}

fn numbers_in(event: &Value) -> Vec<String> {
    let mut fields = fields_in(event, "");
    fields.retain(|field| event.pointer(field).is_some_and(Value::is_number));
    fields
}

/// The fields of an object or the items of a list, each with its place.
fn inside<'a>(value: &'a Value, place: &str) -> Vec<(String, &'a Value)> {
    match value {
        Value::Object(object) => object
            .iter()
            .map(|(key, inner)| (format!("{place}/{key}"), inner))
            .collect(),
        Value::Array(items) => items
            .iter()
            .enumerate()
            .map(|(index, inner)| (format!("{place}/{index}"), inner))
            .collect(),
        _ => Vec::new(),
    }
}

fn with_value(event: &Value, place: &str, value: Value) -> Value {
    let mut event = event.clone();
    *event.pointer_mut(place).expect("the place exists") = value;
    event
}

fn with_unknown_field(event: &Value, object: &str) -> Value {
    let mut event = event.clone();
    event.pointer_mut(object).expect("the object exists")["unknown"] = json!("x");
    event
}

fn without_field(event: &Value, field: &str) -> Value {
    let (object, key) = field.rsplit_once('/').expect("a field has a place");
    let mut event = event.clone();
    event
        .pointer_mut(object)
        .and_then(Value::as_object_mut)
        .and_then(|object| object.remove(key))
        .expect("the field was there");
    event
}
