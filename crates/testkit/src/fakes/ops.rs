use contracts::ports::PortFuture;
use contracts::ports::ops::{
    Export, ExportRequest, FlagSource, JobOutcome, JobRun, NightlyJob, OpsPort, ShareLink,
    SharedRef,
};

use super::{FakeCalls, not_built};

#[derive(Debug, Default)]
pub struct FakeOps {
    pub calls: FakeCalls,
}

impl OpsPort for FakeOps {
    fn store_export(&self, _request: ExportRequest) -> PortFuture<'_, Export> {
        not_built()
    }

    fn record_job_run<'a>(
        &'a self,
        _name: NightlyJob,
        _status: JobOutcome,
        _started_at: &'a str,
        _finished_at: &'a str,
    ) -> PortFuture<'a, ()> {
        not_built()
    }

    fn close_business_day<'a>(&'a self, _date: &'a str) -> PortFuture<'a, JobRun> {
        not_built()
    }

    fn create_share_link<'a>(
        &'a self,
        _kind: &'a str,
        _ref_id: &'a str,
        _ttl_minutes: u32,
    ) -> PortFuture<'a, ShareLink> {
        not_built()
    }

    fn read_share_link<'a>(&'a self, _token: &'a str) -> PortFuture<'a, SharedRef> {
        not_built()
    }
}

#[derive(Debug, Default)]
pub struct FakeFlagSource {
    pub calls: FakeCalls,
}

impl FlagSource for FakeFlagSource {
    fn is_enabled<'a>(&'a self, _key: &'a str) -> PortFuture<'a, bool> {
        not_built()
    }
}
