//! Stands in for other modules in a test: one fake for each port.
//!
//! ```text
//! let venue = Arc::new(FakeVenue::default());
//! venue.calls.prepare("find_table", Ok(Some(table)));
//! let state = State { venue: venue.clone() };   // the code under test asks the fake
//! assert_eq!(venue.calls.all(), [Call { method: "find_table", arguments: json!({ "table_id": "t1" }) }]);
//! assert!(venue.calls.unused().is_empty());     // each prepared answer went out
//! ```

pub mod booking;
pub mod catalog;
pub mod channels;
pub mod content;
pub mod customers;
pub mod fiscal;
pub mod growth;
pub mod identity;
pub mod intel;
pub mod inventory;
pub mod notify;
pub mod ops;
pub mod ordering;
pub mod payments;
pub mod procurement;
pub mod reports;
pub mod venue;

use contracts::ports::{PortError, PortFuture};
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value;

/// One call that a fake got. The arguments have the names of the parameters in the trait,
/// a time is a text such as `2026-12-21T12:00:00Z`.
#[derive(Debug, Clone, PartialEq)]
pub struct Call {
    pub method: &'static str,
    pub arguments: Value,
}

/// What all fakes share: the calls that came in, and the answers that go out.
#[derive(Debug, Default)]
pub struct FakeCalls {}

impl FakeCalls {
    /// Adds an answer for a method. The calls of this method get its answers in this order, and no
    /// call of another method gets one. A kept answer of this method is given no more.
    pub fn prepare<T: Serialize>(&self, _method: &'static str, _answer: Result<T, PortError>) {
        // Not built yet.
    }

    /// The methods that still have a prepared answer, each once and sorted. A test ends with a look
    /// at it: a wrong name in `prepare` stands here too.
    pub fn unused(&self) -> Vec<&'static str> {
        // Not built yet.
        Vec::new()
    }

    /// Every call so far, also those without an answer.
    pub fn all(&self) -> Vec<Call> {
        // Not built yet.
        Vec::new()
    }

    /// The next call is done, but its caller gets `Unavailable`. The prepared answer is kept: the
    /// same method with all the same arguments gives it each time, until `prepare` adds a new answer
    /// for this method.
    pub fn lose_answer(&self) {
        // Not built yet.
    }

    /// Records a call and gives its answer. Without a prepared one it is `Unavailable`.
    /// All of this happens when the call is awaited: before that it has no effect, as in a module.
    /// A prepared answer that is no `T` is a fault of the test: it stops with the name of the method.
    pub fn answer<T>(&self, _method: &'static str, _arguments: Value) -> PortFuture<'_, T>
    where
        T: DeserializeOwned + Send + 'static,
    {
        not_built()
    }
}

/// The answer of a method that is not built yet.
fn not_built<T>() -> PortFuture<'static, T> {
    Box::pin(async { Err(PortError::Unavailable) })
}
