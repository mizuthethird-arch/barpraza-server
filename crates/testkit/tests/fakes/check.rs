//! How a fake gets its test: one `check.call` for each method of its trait.
//! ports_a.rs, ports_b.rs and ports_c.rs of contracts check the form of the values.

use contracts::ports::PortFuture;
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use testkit::fakes::{Call, FakeCalls};

pub const ID: &str = "0b8f9d4e-5a52-4f0e-9c52-0f4f5f0a1b2c";
pub const TIME: &str = "2026-12-21T12:00:00Z";

/// A value of a port from its JSON.
pub fn value<T: DeserializeOwned>(json: &Value) -> T {
    T::deserialize(json).unwrap_or_else(|error| panic!("{json} is no such value: {error}"))
}

/// Calls the methods of one fake, and collects what is wrong.
pub struct Check<'a> {
    calls: &'a FakeCalls,
    wanted: Vec<Call>,
    faults: Vec<String>,
}

impl<'a> Check<'a> {
    pub fn of(calls: &'a FakeCalls) -> Self {
        Self {
            calls,
            wanted: Vec::new(),
            faults: Vec::new(),
        }
    }

    /// Prepares an answer, calls the method and compares what came back and what was recorded.
    pub async fn call<'f, T: Serialize>(
        &mut self,
        method: &'static str,
        arguments: Value,
        answer: Value,
        ask: impl FnOnce() -> PortFuture<'f, T>,
    ) {
        self.calls.prepare(method, Ok(answer.clone()));
        let found = ask().await.map(|found| json!(found));
        if found != Ok(answer.clone()) {
            let fault = format!("{method}: {found:?} instead of the prepared answer {answer}");
            self.faults.push(fault);
        }

        self.wanted.push(Call { method, arguments });
        let recorded = self.calls.all();
        if recorded.last() != self.wanted.last() || recorded.len() != self.wanted.len() {
            let (found, wanted) = (recorded.last(), self.wanted.last());
            self.faults.push(format!(
                "{method}: recorded {found:?} instead of {wanted:?}"
            ));
        }
    }

    pub fn assert_no_faults(self) {
        assert!(!self.wanted.is_empty(), "no method was called");
        assert!(self.faults.is_empty(), "{}", self.faults.join("\n"));
    }
}
