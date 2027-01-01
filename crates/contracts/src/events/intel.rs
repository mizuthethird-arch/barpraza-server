//! The data of the events that intel publishes.
//! A field that the contract requires but that may be null is written as null.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ForecastUpdated {
    pub day: String,
    /// Null when the forecast was made without weather.
    pub weather: Option<ForecastWeather>,
    pub matches: Vec<String>,
    pub items: Vec<ForecastItem>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ForecastWeather {
    pub rain_probability: i64,
    pub temp_min_c: i64,
    pub temp_max_c: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ForecastItem {
    pub variant_id: String,
    pub name: String,
    pub qty: i64,
}
