//! Helpers for the values of the ports. How a test adds its table, as ports_a.rs does:
//! one `PortValue` for each type that a method of the trait takes or gives, with the schema of the
//! operation that the method replaces. Then one call of `assert_values_follow_the_contract`.

use contracts::openapi::Document;
use serde_json::{Value, json};

use super::events::{
    assert_no_faults, fields_in, gaps, list_items_in, places_in, schema_at, with_unknown_field,
    with_value, without_field,
};

/// A value that one module gives to another.
pub struct PortValue {
    pub name: &'static str,
    /// The schema of the old operation. Where the plan wants another form, the test changes it.
    pub schema: Value,
    /// The value with every field that the schema names: no null, no empty list.
    pub sample: Value,
    /// The type of the port, such as `write_back::<VenueTable>`.
    pub write_back: fn(&Value) -> Result<Value, String>,
}

/// The schema of the body that an operation answers. It is null when there is no such operation.
pub fn answered(document: &Document, method: &str, path: &str, status: &str) -> Value {
    let answer = &document.resolved["paths"][path][method]["responses"][status];
    answer["content"]["application/json"]["schema"].clone()
}

/// The schema of the body that an operation takes. It is null when there is no such operation.
pub fn taken(document: &Document, method: &str, path: &str) -> Value {
    let body = &document.resolved["paths"][path][method]["requestBody"];
    body["content"]["application/json"]["schema"].clone()
}

/// The schema of some fields of an object. The others are parameters of the method.
pub fn only(schema: &Value, names: &[&str]) -> Value {
    let mut properties = json!({});
    for name in names {
        properties[*name] = schema["properties"][name].clone();
    }
    json!({
        "type": "object",
        "additionalProperties": false,
        "required": names,
        "properties": properties,
    })
}

/// Changes each value in one place at a time. Its type takes what the contract takes, and writes
/// it back unchanged. It refuses a field that is unknown, missing or of another type.
pub fn assert_values_follow_the_contract(values: &[PortValue]) {
    assert_no_faults(values.iter().flat_map(value_faults).collect());
}

fn value_faults(value: &PortValue) -> Vec<String> {
    let named = |fault: String| format!("{}, {fault}", value.name);
    if value.schema.is_null() {
        return vec![named("the document has no such schema".to_string())];
    }
    let validator = jsonschema::options()
        .should_validate_formats(true)
        .build(&value.schema)
        .unwrap_or_else(|error| panic!("{}: no good schema: {error}", value.name));
    let fits = |body: &Value| validator.is_valid(body);

    let mut faults = gaps(&value.sample, &value.schema, "");
    faults.extend(
        validator
            .iter_errors(&value.sample)
            .map(|error| format!("the contract refuses the sample: {error}")),
    );
    // Without a good sample a changed one says nothing.
    if faults.is_empty() {
        let forms = forms(value, &fits);
        faults.extend(forms.iter().filter_map(|form| form.fault(value.write_back)));
        faults.extend(extra_fields(value));
    }
    faults.into_iter().map(named).collect()
}

/// A changed sample, and what its type may write back. An empty list means: it refuses the body.
struct Form {
    what: String,
    body: Value,
    written: Vec<Value>,
}

impl Form {
    /// The type takes the body when the contract does.
    fn new(what: String, body: Value, is_allowed: bool) -> Self {
        let written = if is_allowed {
            vec![body.clone()]
        } else {
            Vec::new()
        };
        Self {
            what,
            body,
            written,
        }
    }

    fn fault(&self, write_back: fn(&Value) -> Result<Value, String>) -> Option<String> {
        let problem = match write_back(&self.body) {
            Ok(written) if self.written.contains(&written) => return None,
            Ok(_) if self.written.is_empty() => "it is accepted".to_string(),
            Ok(written) => format!("{} becomes {written}", self.body),
            Err(_) if self.written.is_empty() => return None,
            Err(error) => error,
        };
        Some(format!("{}: {problem}", self.what))
    }
}

fn forms(value: &PortValue, fits: &dyn Fn(&Value) -> bool) -> Vec<Form> {
    let full = &value.sample;
    let mut forms = vec![Form::new("every field".to_string(), full.clone(), true)];

    for object in objects_with_named_fields(value) {
        let unknown = with_unknown_field(full, &object);
        forms.push(Form::new(
            format!("unknown field in {object:?}"),
            unknown,
            false,
        ));
    }
    for field in fields_in(full, "") {
        let missing = without_field(full, &field);
        let null = with_value(full, &field, Value::Null);
        // A field that may be null and may be missing says the same in both forms.
        let mut written = vec![missing.clone(), null.clone()];
        written.retain(fits);
        for (what, body) in [("is missing", missing), ("is null", null)] {
            // serde reads an Option in both forms. What counts is the one that it writes.
            if written.is_empty() || fits(&body) {
                forms.push(Form {
                    what: format!("{field} {what}"),
                    body,
                    written: written.clone(),
                });
            }
        }
        let object = with_value(full, &field, json!({}));
        let is_allowed = fits(&object);
        forms.push(Form::new(format!("{field} is {{}}"), object, is_allowed));
    }
    for item in list_items_in(full, "") {
        for other in [json!({}), Value::Null] {
            let what = format!("list item {item} is {other}");
            let body = with_value(full, &item, other);
            let is_allowed = fits(&body);
            forms.push(Form::new(what, body, is_allowed));
        }
    }
    // For JSON schema 1250.0 is an integer, for a struct it is not.
    for number in places_in(full, "", Value::is_number) {
        for decimal in [1250.5, 1250.0] {
            let body = with_value(full, &number, json!(decimal));
            forms.push(Form::new(format!("{number} is {decimal:?}"), body, false));
        }
    }
    // The types need not know the limits of the contract, such as an enum or a longest list.
    // So these bodies count only when the contract takes them.
    for (place, other) in other_values(value) {
        let body = with_value(full, &place, other.clone());
        if fits(&body) {
            forms.push(Form::new(format!("{place} is {other}"), body, true));
        }
    }
    forms
}

/// Places of the sample, each with another value of the same type.
fn other_values(value: &PortValue) -> Vec<(String, Value)> {
    let full = &value.sample;
    let mut others = Vec::new();
    for text in places_in(full, "", Value::is_string) {
        let schema = schema_at(&value.schema, &text);
        let allowed = schema.and_then(|schema| schema["enum"].as_array());
        let texts = allowed.cloned().unwrap_or(vec![json!("another text")]);
        others.extend(texts.into_iter().map(|other| (text.clone(), other)));
    }
    for list in places_in(full, "", Value::is_array) {
        others.push((list.clone(), json!([])));
        // The order and a text that stands twice stay.
        others.push((list, json!(["b", "a", "a"])));
    }
    let mut amounts = places_in(full, "", Value::is_number);
    amounts.retain(|place| place.contains("_cents"));
    for amount in amounts {
        others.push((amount.clone(), json!(5_000_000_000_i64)));
        others.push((amount, json!(-1)));
    }
    others
}

/// An object whose schema has `properties: {}` takes any field.
fn objects_with_named_fields(value: &PortValue) -> Vec<String> {
    let mut objects = places_in(&value.sample, "", Value::is_object);
    objects.retain(|place| {
        let schema = schema_at(&value.schema, place);
        schema.is_some_and(|schema| schema["properties"] != json!({}))
    });
    objects
}

/// Fields of a type that the contract lacks. An optional one changes no body, so only the refusal
/// of an unknown field shows it: serde names there every field that it knows.
fn extra_fields(value: &PortValue) -> Vec<String> {
    let mut faults = Vec::new();
    for object in objects_with_named_fields(value) {
        let unknown = with_unknown_field(&value.sample, &object);
        let Err(error) = (value.write_back)(&unknown) else {
            continue;
        };
        let (_, known) = error.split_once("expected").unwrap_or_default();
        for name in known.split('`').skip(1).step_by(2) {
            let properties = schema_at(&value.schema, &object).map(|schema| &schema["properties"]);
            if properties.is_some_and(|properties| properties.get(name).is_none()) {
                faults.push(format!("the contract has no {object}/{name}"));
            }
        }
    }
    faults
}
