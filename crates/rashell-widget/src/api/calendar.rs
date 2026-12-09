//! Calendar events, read-only, from `.ics` files (vdirsyncer) and khal.

use serde::{Deserialize, Serialize};

/// An event, or one occurrence of a repeating one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Event {
    /// Unix seconds; midnight local time for all-day events.
    pub start: i64,
    pub end: Option<i64>,
    pub all_day: bool,
    pub summary: String,
    pub location: String,
    /// The calendar it comes from: its directory's name, or `khal`.
    pub calendar: String,
}

/// Events from about 40 days ago to 90 days ahead, in order.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Calendar {
    /// Whether any calendar is configured (`[calendar]`).
    pub configured: bool,
    pub events: Vec<Event>,
}
