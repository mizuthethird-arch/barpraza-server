use contracts::ports::PortFuture;
use contracts::ports::venue::{PublicVenueStatus, VenuePort, VenueRules, VenueTable};
use serde_json::json;

use super::FakeCalls;

#[derive(Debug, Default)]
pub struct FakeVenue {
    pub calls: FakeCalls,
}

impl VenuePort for FakeVenue {
    fn rules(&self) -> PortFuture<'_, Option<VenueRules>> {
        self.calls.answer("rules", json!({}))
    }

    fn find_table<'a>(&'a self, table_id: &'a str) -> PortFuture<'a, Option<VenueTable>> {
        let arguments = json!({ "table_id": table_id });
        self.calls.answer("find_table", arguments)
    }

    fn public_status(&self) -> PortFuture<'_, PublicVenueStatus> {
        self.calls.answer("public_status", json!({}))
    }
}
