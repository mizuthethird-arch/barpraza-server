use contracts::ports::PortFuture;
use contracts::ports::intel::{ForecastRun, IntelPort, WeatherRun};
use serde_json::json;

use super::FakeCalls;

#[derive(Debug, Default)]
pub struct FakeIntel {
    pub calls: FakeCalls,
}

impl IntelPort for FakeIntel {
    fn weather_sync(&self) -> PortFuture<'_, WeatherRun> {
        self.calls.answer("weather_sync", json!({}))
    }

    fn forecast_tomorrow(&self) -> PortFuture<'_, ForecastRun> {
        self.calls.answer("forecast_tomorrow", json!({}))
    }
}
