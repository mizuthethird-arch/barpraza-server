use contracts::ports::PortFuture;
use contracts::ports::content::{ContentPort, DraftAnswer, EventDraft, PublishedEvent};
use serde_json::json;

use super::FakeCalls;

#[derive(Debug, Default)]
pub struct FakeContent {
    pub calls: FakeCalls,
}

impl ContentPort for FakeContent {
    fn published_event<'a>(&'a self, id: &'a str) -> PortFuture<'a, Option<PublishedEvent>> {
        let arguments = json!({ "id": id });
        self.calls.answer("published_event", arguments)
    }

    fn draft_event(&self, draft: EventDraft) -> PortFuture<'_, DraftAnswer> {
        let arguments = json!({ "draft": draft });
        self.calls.answer("draft_event", arguments)
    }
}
