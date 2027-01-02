//! Feature flags with a short memory.

use std::sync::Arc;

use contracts::ports::ops::FlagSource;

pub struct Flags;

impl Flags {
    pub fn new(source: Arc<dyn FlagSource>) -> Self {
        let _ = source;
        Self
    }

    pub async fn is_enabled(&self, key: &str) -> bool {
        let _ = key;
        false
    }
}
