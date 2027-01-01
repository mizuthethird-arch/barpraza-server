use contracts::ports::PortFuture;
use contracts::ports::ops::{
    Export, ExportRequest, FlagSource, JobOutcome, JobRun, NightlyJob, OpsPort, ShareLink,
    SharedRef,
};
use serde_json::json;

use super::FakeCalls;

#[derive(Debug, Default)]
pub struct FakeOps {
    pub calls: FakeCalls,
}

impl OpsPort for FakeOps {
    fn store_export(&self, request: ExportRequest) -> PortFuture<'_, Export> {
        let arguments = json!({ "request": request });
        self.calls.answer("store_export", arguments)
    }

    fn record_job_run<'a>(
        &'a self,
        name: NightlyJob,
        status: JobOutcome,
        started_at: &'a str,
        finished_at: &'a str,
    ) -> PortFuture<'a, ()> {
        let arguments = json!({
            "name": name,
            "status": status,
            "started_at": started_at,
            "finished_at": finished_at,
        });
        self.calls.answer("record_job_run", arguments)
    }

    fn close_business_day<'a>(&'a self, date: &'a str) -> PortFuture<'a, JobRun> {
        let arguments = json!({ "date": date });
        self.calls.answer("close_business_day", arguments)
    }

    fn create_share_link<'a>(
        &'a self,
        kind: &'a str,
        ref_id: &'a str,
        ttl_minutes: u32,
    ) -> PortFuture<'a, ShareLink> {
        let arguments = json!({ "kind": kind, "ref_id": ref_id, "ttl_minutes": ttl_minutes });
        self.calls.answer("create_share_link", arguments)
    }

    fn read_share_link<'a>(&'a self, token: &'a str) -> PortFuture<'a, SharedRef> {
        let arguments = json!({ "token": token });
        self.calls.answer("read_share_link", arguments)
    }
}

#[derive(Debug, Default)]
pub struct FakeFlagSource {
    pub calls: FakeCalls,
}

impl FlagSource for FakeFlagSource {
    fn is_enabled<'a>(&'a self, key: &'a str) -> PortFuture<'a, bool> {
        let arguments = json!({ "key": key });
        self.calls.answer("is_enabled", arguments)
    }
}
