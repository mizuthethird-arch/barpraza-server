//! The calls to channels.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use super::{FreeRow, PortFuture};

pub trait ChannelsPort: Send + Sync {
    /// Empty lists for an unknown customer.
    fn customer_data<'a>(&'a self, customer_id: &'a str) -> PortFuture<'a, CustomerData>;
}

/// What channels keeps about a customer: lists of free rows, each with its name.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CustomerData(pub BTreeMap<String, Vec<FreeRow>>);
