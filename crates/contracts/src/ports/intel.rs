//! The calls to intel.

use serde::{Deserialize, Serialize};

use super::PortFuture;

pub trait IntelPort: Send + Sync {
    /// A provider that fails is an answer too: its status is `unavailable`, and the stored weather
    /// stays. Twice does no harm.
    fn weather_sync(&self) -> PortFuture<'_, WeatherRun>;

    /// Twice does no harm: it replaces the forecast of the day. `Refused(feature_disabled)` while its
    /// flag is off, `Refused(sales_unavailable)` when the sales cannot be read.
    fn forecast_tomorrow(&self) -> PortFuture<'_, ForecastRun>;
}

/// How many days of weather were stored.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WeatherRun {
    pub job: String,
    pub status: String,
    pub days: i64,
}

/// The forecast of a day, and the matches that were drafted for the agenda.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ForecastRun {
    pub job: String,
    pub day: String,
    /// The dishes that the kitchen prepares.
    pub items: i64,
    pub weather_used: bool,
    /// The matches that this run drafted for the agenda.
    pub matches: i64,
    /// `ok` or `unavailable`.
    pub fixtures: String,
}
