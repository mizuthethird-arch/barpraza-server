//! Helpers for the events of asyncapi.yaml.

use std::path::Path;
use std::process::Command;
use std::{env, fs};

use contracts::events::{self, EventEnvelope, EventError};
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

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
    /// The struct of the event, such as `write_back::<OrderCreated>`.
    pub write_back: fn(&Value) -> Result<Value, String>,
}

/// Reads data into its struct. The answer is what the struct writes.
pub fn write_back<T: DeserializeOwned + Serialize>(data: &Value) -> Result<Value, String> {
    let read = T::deserialize(data).map_err(|error| error.to_string())?;
    serde_json::to_value(read).map_err(|error| error.to_string())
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

    fn may_be_null(&self, field: &str) -> bool {
        in_data(field).is_some_and(|place| self.nullable.contains(&place))
    }

    fn with_required_fields_only(&self) -> Value {
        let full = self.event();
        let mut fields = fields_in(&full, "");
        fields.retain(|field| !self.requires(field));
        fields
            .iter()
            .fold(full, |event, field| without_field(&event, field))
    }

    /// A field that may be null and may be missing says the same in both forms.
    fn without_optional_nulls(&self, event: &Value) -> Value {
        let mut fields = fields_in(event, "");
        fields.retain(|field| {
            let is_null = event.pointer(field).is_some_and(Value::is_null);
            is_null && self.may_be_null(field) && !self.requires(field)
        });
        fields
            .iter()
            .fold(event.clone(), |event, field| without_field(&event, field))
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

    for object in places_in(&full["data"], "/data", Value::is_object) {
        let unknown = with_unknown_field(&full, &object);
        check(&unknown, false, &format!("unknown field in {object}"));
    }
    for field in fields_in(&full, "") {
        let missing = without_field(&full, &field);
        let is_optional = !sample.requires(&field);
        check(&missing, is_optional, &format!("without {field}"));

        let null = with_value(&full, &field, Value::Null);
        check(
            &null,
            sample.may_be_null(&field),
            &format!("{field} is null"),
        );
    }
    for (what, changed) in with_other_texts(sample.event_type, &full) {
        check(&changed, true, &what);
    }
    for field in places_in(&full, "", Value::is_number) {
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
        let names = names_and_values(samples);
        let faults = samples
            .iter()
            .flat_map(|sample| struct_faults(sample, &names));
        assert_no_faults(faults.collect());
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

/// Every field name in the data of the samples, with each value that it has there.
fn names_and_values(samples: &[Sample]) -> Vec<(String, Value)> {
    let mut names = Vec::new();
    for sample in samples {
        for field in fields_in(&sample.data, "") {
            let (_, name) = field.rsplit_once('/').expect("a field has a place");
            let value = sample.data.pointer(&field).cloned().unwrap_or_default();
            let entry = (name.to_string(), value);
            if !names.contains(&entry) {
                names.push(entry);
            }
        }
    }
    names
}

/// `names` are the fields of all samples. An object refuses each one that it does not have itself.
fn struct_faults(sample: &Sample, names: &[(String, Value)]) -> Vec<String> {
    let full = sample.event();
    if let Some(fault) = sample.fault(&full, true, "every field") {
        return vec![fault];
    }

    let mut faults = Vec::new();
    let mut check_refused = |event: &Value, what: &str| {
        faults.extend(sample.fault(event, false, what));
    };
    for object in places_in(&full["data"], "/data", Value::is_object) {
        let unknown = with_unknown_field(&full, &object);
        check_refused(&unknown, &format!("unknown field in {object}"));

        for (name, value) in names {
            let place = format!("{object}/{name}");
            if full.pointer(&place).is_some() {
                continue;
            }
            // An optional field of any type takes null.
            for value in [value, &Value::Null] {
                let foreign = with_field(&full, &object, name, value.clone());
                check_refused(&foreign, &format!("foreign field {place} is {value}"));
            }
        }
    }
    for item in list_items_in(&full["data"], "/data") {
        let empty = with_value(&full, &item, json!({}));
        check_refused(&empty, &format!("list item {item} is {{}}"));
    }
    for field in fields_in(&full["data"], "/data") {
        let wrong_type = with_value(&full, &field, json!({}));
        check_refused(&wrong_type, &format!("{field} is an object"));

        // An Option stands only where the contract allows null or no field.
        if sample.requires(&field) && !sample.may_be_null(&field) {
            let missing = without_field(&full, &field);
            check_refused(&missing, &format!("without {field}"));
        }
    }
    for field in places_in(&full, "", Value::is_number) {
        let decimal = with_value(&full, &field, json!(1250.5));
        check_refused(&decimal, &format!("{field} is 1250.5"));
    }
    faults
}

/// No schema sees what a struct writes: a null that gets lost, a list in another order.
pub fn assert_structs_write_back_what_they_read(samples: &[Sample]) {
    assert_no_faults(samples.iter().flat_map(write_back_faults).collect());
}

fn write_back_faults(sample: &Sample) -> Vec<String> {
    let mut faults = Vec::new();
    for (what, event) in events_to_write_back(sample) {
        let problem = match (sample.write_back)(&event["data"]) {
            Err(error) => error,
            Ok(data) => {
                let written = with_value(&event, "/data", data);
                if sample.without_optional_nulls(&written) == sample.without_optional_nulls(&event)
                {
                    continue;
                }
                format!("{} becomes {}", event["data"], written["data"])
            }
        };
        faults.push(format!("{}, {what}: {problem}", sample.event_type));
    }
    faults
}

/// Allowed events, each with a word on what it shows.
fn events_to_write_back(sample: &Sample) -> Vec<(String, Value)> {
    let full = sample.event();
    let mut events = vec![
        (
            "only the required fields".to_string(),
            sample.with_required_fields_only(),
        ),
        ("every field".to_string(), full.clone()),
    ];
    for field in fields_in(&full["data"], "/data") {
        if !sample.requires(&field) {
            events.push((format!("without {field}"), without_field(&full, &field)));
        }
        if sample.may_be_null(&field) {
            let null = with_value(&full, &field, Value::Null);
            events.push((format!("{field} is null"), null));
        }
    }
    for list in places_in(&full["data"], "/data", Value::is_array) {
        let empty = with_value(&full, &list, json!([]));
        events.push((format!("{list} is empty"), empty));
        if full
            .pointer(&format!("{list}/0"))
            .is_some_and(Value::is_string)
        {
            let unsorted = with_value(&full, &list, json!(["b", "a", "a"]));
            events.push((format!("{list} is unsorted, with a text twice"), unsorted));
        }
    }
    events.extend(with_other_texts(sample.event_type, &full));
    events
}

/// The event with each text of its data replaced: by every value of its `enum`,
/// or by any other text when the schema sets no rule for it.
fn with_other_texts(event_type: &str, event: &Value) -> Vec<(String, Value)> {
    let document = asyncapi();
    let payload = &document["components"]["messages"][event_type]["payload"];
    let mut events = Vec::new();
    for place in places_in(&event["data"], "/data", Value::is_string) {
        let schema = schema_at(payload, &place);
        let has_rule = ["format", "pattern"]
            .iter()
            .any(|rule| schema.get(rule).is_some());
        let texts = match schema["enum"].as_array() {
            Some(allowed) => allowed.clone(),
            None if has_rule => Vec::new(),
            None => vec![json!("another text")],
        };
        for text in texts {
            let what = format!("{place} is {text}");
            events.push((what, with_value(event, &place, text)));
        }
    }
    events
}

/// The schema of a place in an event. It is null when the contract does not know the place.
fn schema_at<'a>(payload: &'a Value, place: &str) -> &'a Value {
    place.split('/').skip(1).fold(payload, |schema, key| {
        schema
            .get("items")
            .unwrap_or_else(|| &schema["properties"][key])
    })
}

// Places in an event, as JSON pointers

/// The place of a field inside of data: items/0/qty for /data/items/0/qty. The envelope has none.
fn in_data(field: &str) -> Option<&str> {
    field.strip_prefix("/data/")
}

/// Every place whose value is of a kind, also inside of lists. The value itself stands at `place`.
fn places_in(value: &Value, place: &str, is_kind: fn(&Value) -> bool) -> Vec<String> {
    let mut places = Vec::new();
    if is_kind(value) {
        places.push(place.to_string());
    }
    for (inner_place, inner) in inside(value, place) {
        places.extend(places_in(inner, &inner_place, is_kind));
    }
    places
}

/// Every item of every list in a value.
fn list_items_in(value: &Value, place: &str) -> Vec<String> {
    let mut items = Vec::new();
    for (inner_place, inner) in inside(value, place) {
        items.extend(list_items_in(inner, &inner_place));
        if value.is_array() {
            items.push(inner_place);
        }
    }
    items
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
    with_field(event, object, "unknown", json!("x"))
}

fn with_field(event: &Value, object: &str, name: &str, value: Value) -> Value {
    let mut event = event.clone();
    event.pointer_mut(object).expect("the object exists")[name] = value;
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
