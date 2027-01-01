use contracts::ports::PortFuture;
use contracts::ports::identity::{CustomerProfile, IdentityPort, JwkSet, PinCheck, StaffName};
use time::OffsetDateTime;

use super::{FakeCalls, not_built};

#[derive(Debug, Default)]
pub struct FakeIdentity {
    pub calls: FakeCalls,
}

impl IdentityPort for FakeIdentity {
    fn check_pin<'a>(&'a self, _staff_id: &'a str, _pin: &'a str) -> PortFuture<'a, PinCheck> {
        not_built()
    }

    fn list_staff(&self) -> PortFuture<'_, Vec<StaffName>> {
        not_built()
    }

    fn list_people_with<'a>(&'a self, _permission: &'a str) -> PortFuture<'a, Vec<StaffName>> {
        not_built()
    }

    fn profile_of<'a>(&'a self, _customer_id: &'a str) -> PortFuture<'a, Option<CustomerProfile>> {
        not_built()
    }

    fn ended_sessions(&self, _since: OffsetDateTime) -> PortFuture<'_, Vec<String>> {
        not_built()
    }

    fn removed_devices(&self, _since: OffsetDateTime) -> PortFuture<'_, Vec<String>> {
        not_built()
    }

    fn public_keys(&self) -> PortFuture<'_, JwkSet> {
        not_built()
    }
}
