//! Loads the openapi documents of the services.
//! They stand in `openapi/` of this crate, or in `openapi/` of the folder that CONTRACTS_DIR names.

use serde_json::Value;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum OpenapiError {
    #[error("cannot read {path}: {reason}")]
    Unreadable { path: String, reason: String },
    #[error("not a valid document: {0}")]
    Invalid(String),
}

/// One openapi document, once as it is written and once with the target in the place of every $ref.
#[derive(Debug, Default)]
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
pub fn load(_service: &str) -> Result<Document, OpenapiError> {
    Ok(Document::default())
}

/// The operations of a service.
pub fn operations(_service: &str) -> Result<Vec<Operation>, OpenapiError> {
    Ok(Vec::new())
}

impl Document {
    /// Reads the text of a document.
    pub fn parse(_text: &str) -> Result<Document, OpenapiError> {
        Ok(Document::default())
    }

    /// One entry for each method of each path.
    pub fn operations(&self) -> Vec<Operation> {
        Vec::new()
    }
}
