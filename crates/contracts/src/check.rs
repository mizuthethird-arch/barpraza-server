//! Checks the text of an openapi document or of asyncapi.yaml.

use std::collections::HashSet;

use serde_json::Value;

use crate::openapi::{METHODS, OpenapiError, read_yaml, target};

/// One method of one path, as it is written.
struct Operation<'a> {
    /// Such as "get /orders/{order_id}".
    name: String,
    path: &'a str,
    path_item: &'a Value,
    written: &'a Value,
}

/// What is wrong in a document, one text for each fault. A good document has none.
/// It reads the document as it is written: `Document::parse` stops at the first $ref without target.
pub fn lint(text: &str) -> Vec<String> {
    let document = match read_yaml(text) {
        Ok(document) if document.is_object() => document,
        Ok(_) => return vec![OpenapiError::Invalid("it has no keys".to_string()).to_string()],
        Err(error) => return vec![error.to_string()],
    };
    let operations = operations(&document);
    let mut faults = missing_keys(&operations);
    faults.extend(repeated_ids(&operations));
    faults.extend(undeclared_parameters(&document, &operations));
    faults.extend(references_without_target(&document));
    faults.extend(wrong_error_codes(&document));
    faults
}

/// asyncapi.yaml has no paths, so it has no operations here.
fn operations(document: &Value) -> Vec<Operation<'_>> {
    let mut operations = Vec::new();
    for (path, path_item) in document["paths"].as_object().into_iter().flatten() {
        let path_item = without_ref(document, path_item);
        for method in METHODS {
            if let Some(written) = path_item.get(method) {
                operations.push(Operation {
                    name: format!("{method} {path}"),
                    path,
                    path_item,
                    written,
                });
            }
        }
    }
    operations
}

/// Each operation has an operationId, a summary and an x-access, and none of them is empty.
fn missing_keys(operations: &[Operation]) -> Vec<String> {
    let mut faults = Vec::new();
    for operation in operations {
        for key in ["operationId", "summary", "x-access"] {
            let text = operation.written[key].as_str().unwrap_or_default();
            if text.trim().is_empty() {
                faults.push(format!("{} has no {key}", operation.name));
            }
        }
    }
    faults
}

/// No two operations have the same operationId.
fn repeated_ids(operations: &[Operation]) -> Vec<String> {
    let mut seen = HashSet::new();
    let mut faults = Vec::new();
    for operation in operations {
        // An operation without an id is a fault of `missing_keys`.
        let Some(id) = operation.written["operationId"].as_str() else {
            continue;
        };
        if !id.is_empty() && !seen.insert(id) {
            faults.push(format!("{} repeats the operationId {id}", operation.name));
        }
    }
    faults
}

/// Each `{name}` in a path is a path parameter of the operation or of the whole path.
fn undeclared_parameters(document: &Value, operations: &[Operation]) -> Vec<String> {
    let mut faults = Vec::new();
    for operation in operations {
        for name in names_in(operation.path) {
            let is_declared = [operation.path_item, operation.written]
                .iter()
                .any(|place| declares(document, &place["parameters"], name));
            if !is_declared {
                faults.push(format!(
                    "{} does not declare the path parameter {name}",
                    operation.name
                ));
            }
        }
    }
    faults
}

/// The names in the braces of a path.
fn names_in(path: &str) -> impl Iterator<Item = &str> {
    path.split('{')
        .skip(1)
        .filter_map(|rest| rest.split_once('}'))
        .map(|(name, _)| name)
}

fn declares(document: &Value, parameters: &Value, name: &str) -> bool {
    let parameters = parameters.as_array().into_iter().flatten();
    parameters
        .map(|parameter| without_ref(document, parameter))
        .any(|parameter| parameter["in"] == "path" && parameter["name"] == name)
}

/// The target of a node that is a $ref, else the node itself.
fn without_ref<'a>(document: &'a Value, node: &'a Value) -> &'a Value {
    let reference = node["$ref"].as_str();
    reference
        .and_then(|reference| target(document, reference))
        .unwrap_or(node)
}

/// Each $ref points to something in the same file.
fn references_without_target(document: &Value) -> Vec<String> {
    let mut faults = Vec::new();
    for_each_key(document, &mut |key, value| {
        if key == "$ref"
            && let Some(reference) = value.as_str()
            && target(document, reference).is_none()
        {
            faults.push(format!("$ref {reference} points to nothing in this file"));
        }
    });
    faults
}

/// Each code below a key `error` is snake_case: in an example, and as `const` or in `enum` of a schema.
fn wrong_error_codes(document: &Value) -> Vec<String> {
    let mut faults = Vec::new();
    for_each_key(document, &mut |key, error| {
        if key != "error" {
            return;
        }
        for_each_key(error, &mut |key, code| {
            if key != "code" {
                return;
            }
            for code in codes_of(code) {
                if !is_snake_case(code) {
                    faults.push(format!("the error code {code} is not snake_case"));
                }
            }
        });
    });
    faults
}

/// The codes that stand at a key `code`: the text of an example, or the fixed values of a schema.
fn codes_of(code: &Value) -> Vec<&str> {
    let in_enum = code["enum"].as_array().into_iter().flatten();
    [code, &code["const"]]
        .into_iter()
        .chain(in_enum)
        .filter_map(Value::as_str)
        .collect()
}

/// The same rule as the pattern of `code` in the schema Error: ^[a-z][a-z0-9_]*$
fn is_snake_case(code: &str) -> bool {
    code.starts_with(|first: char| first.is_ascii_lowercase())
        && code
            .chars()
            .all(|letter| matches!(letter, 'a'..='z' | '0'..='9' | '_'))
}

/// Calls `look` with each key and its value, at every depth.
fn for_each_key<'a>(node: &'a Value, look: &mut dyn FnMut(&'a str, &'a Value)) {
    match node {
        Value::Object(object) => {
            for (key, value) in object {
                look(key, value);
                for_each_key(value, look);
            }
        }
        Value::Array(items) => {
            for item in items {
                for_each_key(item, look);
            }
        }
        _ => {}
    }
}
