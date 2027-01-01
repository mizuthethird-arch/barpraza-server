//! Helpers for the events of asyncapi.yaml. How a task adds its table, as events_orders.rs does:
//! 1. One `Sample` for each event, with every field that its schema names: no null, no empty list.
//!    What is required, may be null or may be negative comes from the schema.
//! 2. One test for each of `assert_events_follow_the_contract`, `assert_structs_refuse_by_themselves`
//!    and `assert_structs_write_back_what_they_read`. The second one takes the name of its own test:
//!    a name copied from another table turns red.
//!    The first two also check that no error shows a value of the body.
//! 3. The structs, and their lines in `check_struct`.

use std::path::Path;
use std::process::Command;
use std::sync::OnceLock;
use std::{env, fs};

use contracts::events::{self, EventEnvelope, EventError};
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

pub fn asyncapi() -> Value {
    events::asyncapi().expect("asyncapi.yaml loads")
}

/// The schema of each field of an event, the envelope included.
pub fn event_fields(event_type: &str) -> Value {
    let message = asyncapi()["components"]["messages"][event_type].take();
    assert!(message.is_object(), "there is no event {event_type}");
    message["payload"]["properties"].clone()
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

/// What the kitchen prints, in `order.items_sent`.
pub fn ticket() -> Value {
    json!({
        "number": "12",
        "channel": "table",
        "table_label": "4",
        "items": [{ "id": "i1", "name": "Pulpo á feira", "qty": 2, "note": null }],
    })
}

pub fn items_sent(ticket: Option<Value>) -> Value {
    let mut data = json!({ "order_id": "o1", "item_ids": ["i1"], "station": "kitchen" });
    if let Some(ticket) = ticket {
        data["ticket"] = ticket;
    }
    event("order.items_sent", "ordering", &data)
}

pub fn accept(event_type: &str, event: &Value, what: &str) -> EventEnvelope {
    events::parse(event_type, event)
        .unwrap_or_else(|error| panic!("{event_type}, {what}: not accepted: {error}\n{event}"))
}

/// The contract itself must refuse the event. An unknown type or an unreadable asyncapi.yaml is no
/// refusal, and a struct that refuses would hide a rule that the contract has lost.
pub fn assert_refused(event_type: &str, event: &Value, what: &str) {
    let result = events::parse(event_type, event);
    assert!(
        matches!(&result, Err(EventError::Refused { reason, .. }) if reason.contains("rule")),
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

/// Who sends an event and who reads it: one "notifyConsumeAlertRaised:receive" for each operation
/// of asyncapi.yaml, sorted.
pub fn event_operations(event_type: &str) -> Vec<String> {
    let channel = format!("#/channels/{event_type}");
    let document = asyncapi();
    let operations = document["operations"].as_object().into_iter().flatten();
    let mut operations: Vec<String> = operations
        .filter(|(_, operation)| operation["channel"]["$ref"] == channel)
        .map(|(name, operation)| {
            let action = operation["action"].as_str().unwrap_or("nothing");
            format!("{name}:{action}")
        })
        .collect();
    operations.sort();
    operations
}

/// An event with every field that asyncapi.yaml declares.
pub struct Sample {
    pub event_type: &'static str,
    pub producer: &'static str,
    pub data: Value,
    /// The struct of the event, such as `write_back::<OrderCreated>`.
    pub write_back: fn(&Value) -> Result<Value, String>,
}

/// Reads data into its struct. The answer is what the struct writes.
pub fn write_back<T: DeserializeOwned + Serialize>(data: &Value) -> Result<Value, String> {
    let read = T::deserialize(data).map_err(|error| error.to_string())?;
    serde_json::to_value(read).map_err(|error| error.to_string())
}

/// What shall happen to an event. The error of a refusal names the rule of the contract, or the
/// struct. A struct that refuses first would hide a rule that the contract has lost.
#[derive(Clone, Copy)]
enum Wanted {
    Accepted,
    RefusedByRule,
    RefusedByStruct,
}

impl Sample {
    fn event(&self) -> Value {
        event(self.event_type, self.producer, &self.data)
    }

    /// What is wrong when the event is not accepted, or not refused by the one who should refuse.
    fn fault(&self, event: &Value, wanted: Wanted, what: &str) -> Option<String> {
        let refused_by = |word: &str| match events::parse(self.event_type, event) {
            Ok(_) => Some("it is accepted".to_string()),
            Err(EventError::Refused { reason, .. }) if reason.contains(word) => None,
            Err(error) => Some(format!("not refused by the {word}: {error}")),
        };
        let problem = match wanted {
            Wanted::Accepted => match events::parse(self.event_type, event) {
                Ok(accepted) if json!(accepted) == *event => None,
                Ok(_) => Some("it comes back changed".to_string()),
                Err(error) => Some(error.to_string()),
            },
            Wanted::RefusedByRule => refused_by("rule"),
            Wanted::RefusedByStruct => refused_by("struct"),
        }?;
        Some(format!("{}, {what}: {problem}", self.event_type))
    }

    /// The schema of a place in the event. A place that the contract does not know stops the test:
    /// an empty answer would read as "not required" and skip checks without a word.
    fn schema_at(&self, place: &str) -> &'static Value {
        schema_at(payload(self.event_type), place)
            .unwrap_or_else(|| panic!("{}: the contract has no {place}", self.event_type))
    }

    // `contract_faults` compares these three answers with what the contract really accepts.

    fn requires(&self, field: &str) -> bool {
        let (object, key) = field.rsplit_once('/').expect("a field has a place");
        let required = self.schema_at(object)["required"].as_array();
        required.is_some_and(|names| names.contains(&json!(key)))
    }

    fn may_be_null(&self, field: &str) -> bool {
        let types = self.schema_at(field)["type"].as_array();
        types.is_some_and(|types| types.contains(&json!("null")))
    }

    fn may_be_negative(&self, field: &str) -> bool {
        let minimum = self.schema_at(field)["minimum"].as_i64();
        minimum.is_none_or(|minimum| minimum < 0)
    }

    /// A text that needs a form, such as a phone or a date.
    fn has_form(&self, place: &str) -> bool {
        let schema = self.schema_at(place);
        schema.get("format").is_some() || schema.get("pattern").is_some()
    }

    /// A text for which the contract sets no rule.
    fn is_free_text(&self, place: &str) -> bool {
        let schema = self.schema_at(place);
        let rules = ["const", "enum", "format", "pattern"];
        rules.iter().all(|rule| schema.get(rule).is_none())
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

/// The schema of a place inside of a value, such as "/items/0/qty".
pub(super) fn schema_at<'a>(schema: &'a Value, place: &str) -> Option<&'a Value> {
    place.split('/').skip(1).try_fold(schema, |schema, key| {
        let items = schema.get("items");
        items.or_else(|| schema.get("properties")?.get(key))
    })
}

/// The schema of an event, as asyncapi.yaml has it. `open_asyncapi` keeps it under `contract`.
fn payload(event_type: &str) -> &'static Value {
    static DOCUMENT: OnceLock<Value> = OnceLock::new();
    let message = &DOCUMENT.get_or_init(asyncapi)["components"]["messages"][event_type];
    message.get("contract").unwrap_or(&message["payload"])
}

/// What a sample lacks of its schema. No other check sees a field that its struct lacks too.
pub(super) fn gaps(value: &Value, schema: &Value, place: &str) -> Vec<String> {
    match value {
        Value::Null => vec![format!("{place} is null in the sample")],
        Value::Array(items) if items.is_empty() => {
            vec![format!("{place} is an empty list in the sample")]
        }
        Value::Array(_) => inside(value, place)
            .iter()
            .flat_map(|(item_place, item)| gaps(item, &schema["items"], item_place))
            .collect(),
        Value::Object(object) => {
            let Some(properties) = schema["properties"].as_object() else {
                return vec![format!("the schema names no fields for {place}")];
            };
            let gaps_of = |(key, schema): (&String, &Value)| match object.get(key) {
                Some(inner) => gaps(inner, schema, &format!("{place}/{key}")),
                None => vec![format!("{place}/{key} is missing in the sample")],
            };
            properties.iter().flat_map(gaps_of).collect()
        }
        _ => Vec::new(),
    }
}

/// Changes each full event in one place at a time. The contract accepts or refuses each change.
pub fn assert_events_follow_the_contract(samples: &[Sample]) {
    assert_no_faults(samples.iter().flat_map(contract_faults).collect());
}

pub(super) fn assert_no_faults(faults: Vec<String>) {
    assert!(
        faults.is_empty(),
        "{} faults:\n{}",
        faults.len(),
        faults.join("\n")
    );
}

fn contract_faults(sample: &Sample) -> Vec<String> {
    let full = sample.event();
    let mut faults: Vec<String> = gaps(&full, payload(sample.event_type), "")
        .iter()
        .map(|gap| format!("{}: {gap}", sample.event_type))
        .collect();
    faults.extend(sample.fault(&full, Wanted::Accepted, "every field"));
    // Without a full event that is accepted, a refusal of a changed one says nothing.
    if !faults.is_empty() {
        return faults;
    }

    let mut check = |event: &Value, is_allowed: bool, what: &str| {
        let wanted = if is_allowed {
            Wanted::Accepted
        } else {
            Wanted::RefusedByRule
        };
        faults.extend(sample.fault(event, wanted, what));
    };
    let required_only = sample.with_required_fields_only();
    check(&required_only, true, "only the required fields");
    let other = match sample.producer {
        "intel" => "ordering",
        _ => "intel",
    };
    let other_producer = with_value(&full, "/producer", json!(other));
    check(&other_producer, false, &format!("produced by {other}"));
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
    for (what, changed) in with_other_texts(sample, &full) {
        check(&changed, true, &what);
    }
    for field in places_in(&full, "", Value::is_number) {
        let rows = [
            (json!(1250.5), false),
            (json!(5_000_000_000_i64), true),
            (json!(-1), sample.may_be_negative(&field)),
        ];
        for (number, is_allowed) in rows {
            let changed = with_value(&full, &field, number.clone());
            check(&changed, is_allowed, &format!("{field} is {number}"));
        }
    }
    // For JSON schema 1250.0 is an integer, so only the struct refuses it.
    for field in places_in(&full, "", Value::is_number) {
        let decimal = with_value(&full, &field, json!(1250.0));
        let what = format!("{field} is 1250.0");
        faults.extend(sample.fault(&decimal, Wanted::RefusedByStruct, &what));
    }
    faults.extend(shown_values(sample));
    faults
}

/// A text and a number that stand in no sample and in no contract.
const MARKER_TEXT: &str = "text-of-the-body";
const MARKER_NUMBER: i64 = 918_273_645;

/// An error can reach a log, and a body can hold personal data. So no error shows a marker that
/// stands in the body: as a text, a number, a list item, a field name or the value of a neighbour.
/// A marker does not fit where a text needs a form. There the value of the sample is the marker.
fn shown_values(sample: &Sample) -> Vec<String> {
    let full = sample.event();
    let mut events = Vec::new();
    for place in places_in(&full, "", |_| true) {
        for marker in [
            json!(MARKER_TEXT),
            json!(MARKER_NUMBER),
            json!([MARKER_TEXT]),
            json!({ MARKER_TEXT: MARKER_TEXT }),
        ] {
            let what = format!("{place} is {marker}");
            events.push((what, with_value(&full, &place, marker)));
        }
    }
    for object in places_in(&full, "", Value::is_object) {
        let unknown = with_field(&full, &object, MARKER_TEXT, json!(MARKER_NUMBER));
        events.push((format!("{MARKER_TEXT} in {object}"), unknown));
    }

    let mut free_texts = places_in(&full, "", Value::is_string);
    free_texts.retain(|place| sample.is_free_text(place));
    let marked = free_texts.iter().fold(full.clone(), |event, place| {
        with_value(&event, place, json!(MARKER_TEXT))
    });
    let numbers = places_in(&full, "", Value::is_number);
    let marked = numbers.iter().fold(marked, |event, place| {
        with_value(&event, place, json!(MARKER_NUMBER))
    });
    for field in fields_in(&full, "") {
        let missing = without_field(&marked, &field);
        events.push((format!("marked values, without {field}"), missing));
    }

    let mut markers = vec![MARKER_TEXT.to_string(), MARKER_NUMBER.to_string()];
    let mut formed_texts = places_in(&full, "", Value::is_string);
    formed_texts.retain(|place| sample.has_form(place));
    let values = formed_texts.iter().map(|place| full.pointer(place));
    markers.extend(values.filter_map(|value| Some(value?.as_str()?.to_string())));

    let faults = events.iter().filter_map(|(what, event)| {
        let problem = match events::parse(sample.event_type, event) {
            Ok(_) => return None,
            Err(error @ EventError::Refused { .. }) => {
                let text = format!("{error} {error:?}");
                if !markers.iter().any(|marker| text.contains(marker)) {
                    return None;
                }
                format!("the error shows a value of the body: {error}")
            }
            // Another error says nothing about the texts of a refusal.
            Err(error) => error.to_string(),
        };
        Some(format!("{}, {what}: {problem}", sample.event_type))
    });
    faults.collect()
}

/// The schema of asyncapi.yaml refuses a bad body before the struct sees it.
/// Here the schemas accept every body, so only the struct is left to refuse.
/// `name` is the test that makes this call. It runs itself again in a child process,
/// because CONTRACTS_DIR belongs to a whole process.
pub fn assert_structs_refuse_by_themselves(name: &str, samples: &[Sample]) {
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    let is_child = env::var_os("CONTRACTS_DIR").is_some_and(|value| value == folder.as_os_str());
    // The types show that the child checks these samples, not those of another test.
    let types: Vec<&str> = samples.iter().map(|sample| sample.event_type).collect();
    let started = format!("the structs of {name} are checked: {types:?}");
    if is_child {
        println!("{started}");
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
        output.contains(&started),
        "{name} is not the name of the test that checks {types:?}:\n{output}"
    );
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
        message["contract"] = message["payload"].take();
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
    if let Some(fault) = sample.fault(&full, Wanted::Accepted, "every field") {
        return vec![fault];
    }

    let mut faults = Vec::new();
    let mut check_refused = |event: &Value, what: &str| {
        faults.extend(sample.fault(event, Wanted::RefusedByStruct, what));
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
        if !sample.may_be_null(&item) {
            let null = with_value(&full, &item, Value::Null);
            check_refused(&null, &format!("list item {item} is null"));
        }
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
    faults.extend(shown_values(sample));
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
    events.extend(with_other_texts(sample, &full));
    events
}

/// The event with each text of its data replaced: by every value of its `enum`,
/// or by any other text when the schema sets no rule for it.
fn with_other_texts(sample: &Sample, event: &Value) -> Vec<(String, Value)> {
    let mut events = Vec::new();
    for place in places_in(&event["data"], "/data", Value::is_string) {
        let texts = match sample.schema_at(&place)["enum"].as_array() {
            Some(allowed) => allowed.clone(),
            None if sample.is_free_text(&place) => vec![json!("another text")],
            None => Vec::new(),
        };
        for text in texts {
            let what = format!("{place} is {text}");
            events.push((what, with_value(event, &place, text)));
        }
    }
    events
}

// Places in an event, as JSON pointers

/// Every place whose value is of a kind, also inside of lists. The value itself stands at `place`.
pub(super) fn places_in(value: &Value, place: &str, is_kind: fn(&Value) -> bool) -> Vec<String> {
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
pub(super) fn list_items_in(value: &Value, place: &str) -> Vec<String> {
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
pub(super) fn fields_in(value: &Value, place: &str) -> Vec<String> {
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

pub(super) fn with_value(event: &Value, place: &str, value: Value) -> Value {
    let mut event = event.clone();
    *event.pointer_mut(place).expect("the place exists") = value;
    event
}

pub(super) fn with_unknown_field(event: &Value, object: &str) -> Value {
    with_field(event, object, "unknown", json!("x"))
}

fn with_field(event: &Value, object: &str, name: &str, value: Value) -> Value {
    let mut event = event.clone();
    event.pointer_mut(object).expect("the object exists")[name] = value;
    event
}

pub(super) fn without_field(event: &Value, field: &str) -> Value {
    let (object, key) = field.rsplit_once('/').expect("a field has a place");
    let mut event = event.clone();
    event
        .pointer_mut(object)
        .and_then(Value::as_object_mut)
        .and_then(|object| object.remove(key))
        .expect("the field was there");
    event
}
