use contracts::ports::PortFuture;
use contracts::ports::content::{ContentPort, DraftAnswer, EventDraft, PublishedEvent};

use super::{FakeCalls, not_built};

#[derive(Debug, Default)]
pub struct FakeContent {
    pub calls: FakeCalls,
}

impl ContentPort for FakeContent {
    fn published_event<'a>(&'a self, _id: &'a str) -> PortFuture<'a, Option<PublishedEvent>> {
        not_built()
    }

    fn draft_event(&self, _draft: EventDraft) -> PortFuture<'_, DraftAnswer> {
        not_built()
    }
}
