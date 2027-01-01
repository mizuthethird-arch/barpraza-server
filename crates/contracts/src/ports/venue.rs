//! The calls to venue.

use serde::{Deserialize, Serialize};

use super::PortFuture;

pub trait VenuePort: Send + Sync {
    /// None when the venue has no settings yet.
    fn rules(&self) -> PortFuture<'_, Option<VenueRules>>;

    /// None for any unknown text. A table that is not in use comes too: look at `is_active`.
    fn find_table<'a>(&'a self, table_id: &'a str) -> PortFuture<'a, Option<VenueTable>>;

    /// An order can be taken only when `accepting_orders` and `open_now` are both true.
    fn public_status(&self) -> PortFuture<'_, PublicVenueStatus>;
}

/// When the venue takes orders.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VenueRules {
    pub read_at: String,
    pub accepting_orders: bool,
    pub paused: bool,
    pub paused_until: Option<String>,
    pub min_prep_minutes: i64,
    pub last_order_before_close_min: i64,
    pub slot_minutes: i64,
    pub max_orders_per_slot: i64,
    pub week: Vec<WeekdayShifts>,
    /// Days that differ from the week.
    pub closures: Vec<Closure>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WeekdayShifts {
    pub weekday: i64,
    pub shifts: Vec<Shift>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Closure {
    pub date: String,
    pub shifts: Vec<Shift>,
}

/// Two times of the day, such as `20:00` and `01:30`: it can end after midnight.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Shift {
    pub opens_at: String,
    pub closes_at: String,
}

/// A table with its zone.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VenueTable {
    pub id: String,
    pub label: String,
    pub zone_name: String,
    pub is_active: bool,
}

/// What everybody may know: open or closed, when it closes, and when it opens next today.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PublicVenueStatus {
    pub accepting_orders: bool,
    pub online_payment_enabled: bool,
    pub paused_until: Option<String>,
    pub open_now: bool,
    pub closes_at: Option<String>,
    pub opens_at: Option<String>,
    pub demo_mode: bool,
    pub closed_reason: Option<String>,
}
