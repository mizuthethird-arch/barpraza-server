use contracts::ports::PortFuture;
use contracts::ports::venue::{PublicVenueStatus, VenuePort, VenueRules, VenueTable};

use super::{FakeCalls, not_built};

#[derive(Debug, Default)]
pub struct FakeVenue {
    pub calls: FakeCalls,
}

impl VenuePort for FakeVenue {
    fn rules(&self) -> PortFuture<'_, Option<VenueRules>> {
        not_built()
    }

    fn find_table<'a>(&'a self, _table_id: &'a str) -> PortFuture<'a, Option<VenueTable>> {
        not_built()
    }

    fn public_status(&self) -> PortFuture<'_, PublicVenueStatus> {
        not_built()
    }
}
