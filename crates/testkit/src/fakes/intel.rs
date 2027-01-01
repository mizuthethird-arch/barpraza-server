use contracts::ports::PortFuture;
use contracts::ports::intel::{ForecastRun, IntelPort, WeatherRun};

use super::{FakeCalls, not_built};

#[derive(Debug, Default)]
pub struct FakeIntel {
    pub calls: FakeCalls,
}

impl IntelPort for FakeIntel {
    fn weather_sync(&self) -> PortFuture<'_, WeatherRun> {
        not_built()
    }

    fn forecast_tomorrow(&self) -> PortFuture<'_, ForecastRun> {
        not_built()
    }
}
