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

use std::collections::{BTreeMap, VecDeque};
use std::mem;
use std::sync::{Mutex, MutexGuard};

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

/// A prepared value is kept as JSON, so one list holds the answers of every type.
type Answer = Result<Value, PortError>;

/// What all fakes share: the calls that came in, and the answers that go out.
#[derive(Debug, Default)]
pub struct FakeCalls {
    state: Mutex<State>,
}

#[derive(Debug, Default)]
struct State {
    calls: Vec<Call>,
    prepared: BTreeMap<&'static str, VecDeque<Answer>>,
    /// Each lost answer with its call.
    kept: Vec<(Call, Answer)>,
    loses_next_answer: bool,
}

impl FakeCalls {
    /// Adds an answer for a method. The calls of this method get its answers in this order, and no
    /// call of another method gets one. A kept answer of this method is given no more.
    pub fn prepare<T: Serialize>(&self, method: &'static str, answer: Result<T, PortError>) {
        let answer = answer.map(|value| {
            serde_json::to_value(value)
                .unwrap_or_else(|error| panic!("the answer for {method} is no JSON: {error}"))
        });
        let mut state = self.state();
        state.kept.retain(|(call, _)| call.method != method);
        state.prepared.entry(method).or_default().push_back(answer);
    }

    /// The methods that still have a prepared answer, each once and sorted. A test ends with a look
    /// at it: a wrong name in `prepare` stands here too.
    pub fn unused(&self) -> Vec<&'static str> {
        let state = self.state();
        let left = state.prepared.iter().filter(|(_, left)| !left.is_empty());
        left.map(|(method, _)| *method).collect()
    }

    /// Every call so far, also those without an answer.
    pub fn all(&self) -> Vec<Call> {
        self.state().calls.clone()
    }

    /// The next call is done, but its caller gets `Unavailable`. The prepared answer is kept: the
    /// same method with all the same arguments gives it each time, until `prepare` adds a new answer
    /// for this method.
    pub fn lose_answer(&self) {
        self.state().loses_next_answer = true;
    }

    /// Records a call and gives its answer. Without a prepared one it is `Unavailable`.
    /// All of this happens when the call is awaited: before that it has no effect, as in a module.
    /// A prepared answer that is no `T` is a fault of the test: it stops with the name of the method.
    pub fn answer<T>(&self, method: &'static str, arguments: Value) -> PortFuture<'_, T>
    where
        T: DeserializeOwned + Send + 'static,
    {
        Box::pin(async move {
            let value = self.state().take_answer(Call { method, arguments })?;
            let value = serde_json::from_value(value).unwrap_or_else(|error| {
                panic!("the answer prepared for {method} has another type: {error}")
            });
            Ok(value)
        })
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().expect("no call panics with the lock")
    }
}

impl State {
    fn take_answer(&mut self, call: Call) -> Answer {
        self.calls.push(call.clone());
        let is_lost = mem::take(&mut self.loses_next_answer);

        let kept = self.kept.iter().find(|(lost_call, _)| *lost_call == call);
        if let Some((_, answer)) = kept {
            return if is_lost {
                Err(PortError::Unavailable)
            } else {
                answer.clone()
            };
        }

        let prepared = self.prepared.get_mut(call.method);
        let answer = prepared
            .and_then(VecDeque::pop_front)
            .unwrap_or(Err(PortError::Unavailable));
        if is_lost {
            self.kept.push((call, answer));
            return Err(PortError::Unavailable);
        }
        answer
    }
}
