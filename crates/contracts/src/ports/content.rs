//! The calls to content.

use serde::{Deserialize, Serialize};

use super::PortFuture;

pub trait ContentPort: Send + Sync {
    /// None for an unknown event and for one that is not published.
    fn published_event<'a>(&'a self, id: &'a str) -> PortFuture<'a, Option<PublishedEvent>>;

    /// The same `source_ref` again changes nothing. `Refused(validation_error)`.
    fn draft_event(&self, draft: EventDraft) -> PortFuture<'_, DraftAnswer>;
}

/// What a booking needs of an event. Without a capacity there is no limit.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PublishedEvent {}

/// An event for the agenda, with the origin that it comes from.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EventDraft {}

/// If a draft was made, or the origin had one already.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DraftAnswer {}
