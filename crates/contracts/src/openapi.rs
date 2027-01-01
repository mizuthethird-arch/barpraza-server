//! Loads the openapi documents of the services.
//! They stand in `openapi/` of this crate, or in `openapi/` of the folder that CONTRACTS_DIR names.

use std::path::{Path, PathBuf};
use std::{env, fs};

use saphyr::{LoadableYamlNode, Scalar, Yaml};
use serde_json::{Map, Number, Value, json};
use thiserror::Error;

pub(crate) const METHODS: [&str; 8] = [
    "get", "put", "post", "delete", "options", "head", "patch", "trace",
];

#[derive(Debug, Error)]
pub enum OpenapiError {
    #[error("cannot read {path}: {reason}")]
    Unreadable { path: String, reason: String },
    #[error("not a valid document: {0}")]
    Invalid(String),
}

/// One openapi document, once as it is written and once with the target in the place of every $ref.
#[derive(Debug)]
pub struct Document {
    pub raw: Value,
    pub resolved: Value,
}

/// One method of one path. The method is in small letters, as in the document.
#[derive(Debug)]
pub struct Operation {
    pub method: String,
    pub path: String,
    pub operation_id: Option<String>,
    pub access: Option<String>,
    pub statuses: Vec<String>,
}

/// Reads the document of a service, such as "staffing".
pub fn load(service: &str) -> Result<Document, OpenapiError> {
    let file = contracts_dir()
        .join("openapi")
        .join(format!("{service}.yaml"));
    Document::read(&file)
}

/// The operations of a service.
pub fn operations(service: &str) -> Result<Vec<Operation>, OpenapiError> {
    Ok(load(service)?.operations())
}

/// The folder that CONTRACTS_DIR names, or else the folder of this crate.
pub(crate) fn contracts_dir() -> PathBuf {
    env::var_os("CONTRACTS_DIR")
        .map_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")), PathBuf::from)
}

impl Document {
    /// Reads the text of a document.
    pub fn parse(text: &str) -> Result<Document, OpenapiError> {
        let raw = read_yaml(text)?;
        let resolved = resolve(&raw, &raw, &mut Vec::new())?;
        Ok(Document { raw, resolved })
    }

    pub(crate) fn read(file: &Path) -> Result<Document, OpenapiError> {
        let text = fs::read_to_string(file).map_err(|error| OpenapiError::Unreadable {
            path: file.display().to_string(),
            reason: error.to_string(),
        })?;
        Document::parse(&text)
    }

    /// One entry for each method of each path.
    pub fn operations(&self) -> Vec<Operation> {
        let mut operations = Vec::new();
        let paths = self.resolved["paths"].as_object();
        for (path, item) in paths.into_iter().flatten() {
            for method in METHODS {
                if let Some(written) = item.get(method) {
                    operations.push(operation(method, path, written));
                }
            }
        }
        operations
    }

    /// The JSON schema of the JSON body that an operation answers with a status, if it has one.
    pub fn schema_of(&self, operation: &Operation, status: &str) -> Option<Value> {
        let answer = &self.resolved["paths"][&operation.path][&operation.method]["responses"];
        let schema = &answer[status]["content"]["application/json"]["schema"];
        (!schema.is_null()).then(|| with_null_types(schema))
    }
}

fn operation(method: &str, path: &str, written: &Value) -> Operation {
    let text = |key: &str| written[key].as_str().map(str::to_string);
    let responses = written["responses"].as_object();
    Operation {
        method: method.to_string(),
        path: path.to_string(),
        operation_id: text("operationId"),
        access: text("x-access"),
        statuses: responses.into_iter().flat_map(Map::keys).cloned().collect(),
    }
}

/// The one document of a YAML text, as JSON.
pub(crate) fn read_yaml(text: &str) -> Result<Value, OpenapiError> {
    let invalid = |problem: String| OpenapiError::Invalid(problem);
    let documents = Yaml::load_from_str(text).map_err(|error| invalid(error.to_string()))?;
    match documents.as_slice() {
        [document] if !document.is_null() => to_json(document).map_err(invalid),
        [_] | [] => Err(invalid("the document is empty".to_string())),
        _ => Err(invalid("there is more than one document".to_string())),
    }
}

/// A date without quotes is a text here. A key must be a text, as in JSON.
fn to_json(yaml: &Yaml) -> Result<Value, String> {
    match yaml {
        Yaml::Value(Scalar::Null) => Ok(Value::Null),
        Yaml::Value(Scalar::Boolean(boolean)) => Ok(Value::from(*boolean)),
        Yaml::Value(Scalar::Integer(integer)) => Ok(Value::from(*integer)),
        Yaml::Value(Scalar::FloatingPoint(number)) => Number::from_f64(number.into_inner())
            .map(Value::Number)
            .ok_or_else(|| format!("{number} is not a number of JSON")),
        Yaml::Value(Scalar::String(text)) => Ok(Value::from(text.as_ref())),
        Yaml::Sequence(items) => items.iter().map(to_json).collect(),
        Yaml::Mapping(entries) => entries
            .iter()
            .map(|(key, value)| {
                let key = key.as_str().ok_or("a key is not a text")?;
                Ok((key.to_string(), to_json(value)?))
            })
            .collect(),
        _ => Err("a value has no form in JSON".to_string()),
    }
}

/// Puts the target in the place of every $ref. `open` holds the references on the way to this node.
fn resolve(node: &Value, root: &Value, open: &mut Vec<String>) -> Result<Value, OpenapiError> {
    match node {
        Value::Object(object) => resolve_object(object, root, open),
        Value::Array(items) => items
            .iter()
            .map(|item| resolve(item, root, open))
            .collect::<Result<_, _>>()
            .map(Value::Array),
        other => Ok(other.clone()),
    }
}

/// Keys beside a $ref, such as a description, stay. They win over the same key of the target.
fn resolve_object(
    object: &Map<String, Value>,
    root: &Value,
    open: &mut Vec<String>,
) -> Result<Value, OpenapiError> {
    let mut resolved = Map::new();
    if let Some(Value::String(reference)) = object.get("$ref") {
        match follow(reference, root, open)? {
            Value::Object(target) => resolved = target,
            other => return Ok(other),
        }
    }
    for (key, value) in object {
        if key != "$ref" || !value.is_string() {
            resolved.insert(key.clone(), resolve(value, root, open)?);
        }
    }
    Ok(Value::Object(resolved))
}

/// What a reference points to. Another file counts as nothing.
pub(crate) fn target<'a>(root: &'a Value, reference: &str) -> Option<&'a Value> {
    root.pointer(reference.strip_prefix('#')?)
}

/// The resolved target of a reference inside the same document.
fn follow(reference: &str, root: &Value, open: &mut Vec<String>) -> Result<Value, OpenapiError> {
    let invalid = |problem: &str| OpenapiError::Invalid(format!("$ref {reference} {problem}"));
    let target =
        target(root, reference).ok_or_else(|| invalid("points to nothing in this file"))?;
    if open.iter().any(|seen| seen == reference) {
        return Err(invalid("points back to itself"));
    }

    open.push(reference.to_string());
    let resolved = resolve(target, root, open);
    open.pop();
    resolved
}

/// JSON schema does not know `nullable: true`. It becomes a choice between the schema and null.
fn with_null_types(schema: &Value) -> Value {
    match schema {
        Value::Object(object) => {
            let mut object: Map<String, Value> = object
                .iter()
                .map(|(key, value)| (key.clone(), with_null_types(value)))
                .collect();
            if object.get("nullable") == Some(&Value::Bool(true)) {
                object.remove("nullable");
                json!({ "anyOf": [object, { "type": "null" }] })
            } else {
                Value::Object(object)
            }
        }
        Value::Array(items) => items.iter().map(with_null_types).collect(),
        other => other.clone(),
    }
}
