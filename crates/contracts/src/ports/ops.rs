//! The calls to ops.

use std::fmt;

use serde::{Deserialize, Serialize};

use super::PortFuture;

pub trait OpsPort: Send + Sync {
    /// There is no key: a second call stores a second file. A store that fails is an answer too, with
    /// the status `failed` and without a url. The url is good for 15 minutes.
    /// `Refused(validation_error)`.
    fn store_export(&self, request: ExportRequest) -> PortFuture<'_, Export>;

    /// The times are RFC 3339. The newest report of a job and a day in Madrid replaces the others, so
    /// twice does no harm. `Refused(validation_error)`, also for an end before the start.
    fn record_job_run<'a>(
        &'a self,
        name: NightlyJob,
        status: JobOutcome,
        started_at: &'a str,
        finished_at: &'a str,
    ) -> PortFuture<'a, ()>;

    /// `date` is `YYYY-MM-DD`. Twice does no harm: a closed day stays as it is, and its run comes
    /// again.
    /// `Refused(validation_error)`, or `Refused(job_running)` while another one closes the day.
    fn close_business_day<'a>(&'a self, date: &'a str) -> PortFuture<'a, JobRun>;

    /// There is no key: a second call makes a second link, and the first one still works.
    /// `ttl_minutes` is 1 to 10,080. `Refused(validation_error)`, also for an empty text.
    fn create_share_link<'a>(
        &'a self,
        kind: &'a str,
        ref_id: &'a str,
        ttl_minutes: u32,
    ) -> PortFuture<'a, ShareLink>;

    /// `NotFound` for an unknown token, `Refused(link_expired)` for a link over its time.
    fn read_share_link<'a>(&'a self, token: &'a str) -> PortFuture<'a, SharedRef>;
}

/// Where the flags of the kernel come from.
pub trait FlagSource: Send + Sync {
    /// An unknown key is `Ok(false)`. A source that cannot be read is `Unavailable`, never false.
    fn is_enabled<'a>(&'a self, key: &'a str) -> PortFuture<'a, bool>;
}

/// A job that reports how it went.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum NightlyJob {
    Forecast,
    WeatherSync,
    CostRefresh,
    CleanupUnconfirmedPhotos,
}

/// How a job went.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum JobOutcome {
    Done,
    Failed,
}

/// The lines of a CSV file, the header first.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExportRequest {
    pub venue_id: String,
    pub kind: String,
    pub requested_by: String,
    pub rows: Vec<Vec<String>>,
}

/// A stored file, and where to get it. The url opens the file for anybody: `{:?}` does not show it.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Export {
    pub id: String,
    pub kind: String,
    pub status: String,
    pub url: Option<String>,
    pub expires_at: Option<String>,
}

impl fmt::Debug for Export {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Export")
            .field("id", &self.id)
            .field("kind", &self.kind)
            .field("status", &self.status)
            .field("expires_at", &self.expires_at)
            .finish_non_exhaustive()
    }
}

/// The run that closes a day.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct JobRun {
    pub name: String,
    pub run_key: String,
    pub status: String,
}

/// A link with its token. Only this answer has the token, and `{:?}` does not show it.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ShareLink {
    pub token: String,
    pub expires_at: String,
}

impl fmt::Debug for ShareLink {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ShareLink")
            .field("expires_at", &self.expires_at)
            .finish_non_exhaustive()
    }
}

/// What a link points to.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SharedRef {
    pub kind: String,
    pub ref_id: String,
}
