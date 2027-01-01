use contracts::ports::PortFuture;
use contracts::ports::identity::{CustomerProfile, IdentityPort, JwkSet, PinCheck, StaffName};
use serde_json::json;
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;

use super::FakeCalls;

#[derive(Debug, Default)]
pub struct FakeIdentity {
    pub calls: FakeCalls,
}

impl IdentityPort for FakeIdentity {
    fn check_pin<'a>(&'a self, staff_id: &'a str, pin: &'a str) -> PortFuture<'a, PinCheck> {
        let arguments = json!({ "staff_id": staff_id, "pin": pin });
        self.calls.answer("check_pin", arguments)
    }

    fn list_staff(&self) -> PortFuture<'_, Vec<StaffName>> {
        self.calls.answer("list_staff", json!({}))
    }

    fn list_people_with<'a>(&'a self, permission: &'a str) -> PortFuture<'a, Vec<StaffName>> {
        let arguments = json!({ "permission": permission });
        self.calls.answer("list_people_with", arguments)
    }

    fn profile_of<'a>(&'a self, customer_id: &'a str) -> PortFuture<'a, Option<CustomerProfile>> {
        let arguments = json!({ "customer_id": customer_id });
        self.calls.answer("profile_of", arguments)
    }

    fn ended_sessions(&self, since: OffsetDateTime) -> PortFuture<'_, Vec<String>> {
        let arguments = json!({ "since": rfc3339(since) });
        self.calls.answer("ended_sessions", arguments)
    }

    fn removed_devices(&self, since: OffsetDateTime) -> PortFuture<'_, Vec<String>> {
        let arguments = json!({ "since": rfc3339(since) });
        self.calls.answer("removed_devices", arguments)
    }

    fn public_keys(&self) -> PortFuture<'_, JwkSet> {
        self.calls.answer("public_keys", json!({}))
    }
}

fn rfc3339(time: OffsetDateTime) -> String {
    time.format(&Rfc3339).expect("a year of four digits")
}
