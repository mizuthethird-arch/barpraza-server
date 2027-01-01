//! Checks the text of an openapi document or of asyncapi.yaml.

/// What is wrong in a document, one text for each fault. A good document has none.
pub fn lint(_text: &str) -> Vec<String> {
    vec!["lint is not built yet".to_string()]
}
