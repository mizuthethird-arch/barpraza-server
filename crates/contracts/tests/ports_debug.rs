//! `{:?}` of a value ends in a log sooner or later. It must not show what opens something: a code,
//! a token or a link. Nor whom a message goes to, and what it says.

use std::fmt::Debug;

use contracts::ports::notify::{DirectMessage, SupplierMessage};
use contracts::ports::ops::{Export, ShareLink};
use contracts::ports::payments::GiftCardSession;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

const TIME: &str = "2026-12-21T12:00:00Z";

#[test]
fn debug_shows_no_secret_of_a_value() {
    // Each secret of a sample holds the word "hidden" and the name of its field.
    let rows = [
        shown::<DirectMessage>(json!({
            "template": "staff_magic_link", "channel": "email", "to": "hidden-to@example.com",
            "locale": "gl", "variables": { "link": "https://example.com/hidden-variable" },
        })),
        shown::<SupplierMessage>(json!({
            "channel": "email", "to": "hidden-to@example.com", "subject": "hidden-subject",
            "text": "hidden-text",
        })),
        shown::<ShareLink>(json!({ "token": "hidden-token", "expires_at": TIME })),
        shown::<Export>(json!({
            "id": "e1", "kind": "stock", "status": "ready",
            "url": "https://files.example.com/hidden-url", "expires_at": TIME,
        })),
        shown::<GiftCardSession>(json!({ "redirect_url": "https://pay.example.com/hidden-url" })),
    ];

    let faults: Vec<String> = rows
        .into_iter()
        .filter_map(|row| match row {
            Ok(text) => text.contains("hidden").then_some(text),
            Err(error) => Some(error),
        })
        .collect();
    assert!(faults.is_empty(), "{faults:#?}");
}

/// The value of a sample as `{:?}` writes it.
fn shown<T: DeserializeOwned + Debug>(sample: Value) -> Result<String, String> {
    let name = std::any::type_name::<T>();
    match T::deserialize(sample) {
        Ok(value) => Ok(format!("{value:?}")),
        Err(error) => Err(format!("the sample is no {name}: {error}")),
    }
}
