//! The calls to content.

use serde::{Deserialize, Serialize};

use super::PortFuture;

pub trait ContentPort: Send + Sync {
    /// None for an event that is unknown, not published or over.
    fn published_event<'a>(&'a self, id: &'a str) -> PortFuture<'a, Option<PublishedEvent>>;

    /// The key is the `source_ref`: the same one again changes nothing, also with another text, and
    /// the answer says that no draft was made. `Refused(validation_error)`.
    fn draft_event(&self, draft: EventDraft) -> PortFuture<'_, DraftAnswer>;
}

/// What a booking needs of an event. Without a capacity there is no limit.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PublishedEvent {
    pub starts_at: String,
    pub capacity: Option<i64>,
    pub rsvp_enabled: bool,
}

/// An event for the agenda, with the origin that it comes from.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EventDraft {
    pub source_ref: String,
    pub title: String,
    pub category: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    pub starts_at: String,
}

/// If a draft was made, or the origin had one already.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DraftAnswer {
    pub created: bool,
}
