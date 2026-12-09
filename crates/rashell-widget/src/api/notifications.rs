//! The notification center.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Notification {
    pub id: u32,
    pub app: String,
    pub summary: String,
    pub body: String,
    /// Unix time in seconds.
    pub time: i64,
    /// 0 low, 1 normal, 2 critical.
    pub urgency: u8,
    /// `(key, label)` of its actions.
    pub actions: Vec<(String, String)>,
    /// Its picture: an icon name or a file path.
    pub icon: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Notifications {
    /// Whether rashell's notification daemon runs.
    pub available: bool,
    pub dnd: bool,
    /// Until when do not disturb stays on (unix seconds), when timed.
    pub dnd_until: Option<i64>,
    /// The newest first.
    pub history: Vec<Notification>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum NotificationAction {
    SetDnd(bool),
    /// Do not disturb for that many minutes.
    DndFor(u32),
    /// Do not disturb until the next `hour:minute` (local time), e.g. 7:00
    /// for "until morning".
    DndUntil { hour: u8, minute: u8 },
    Dismiss(u32),
    Clear,
    /// Runs an action of a notification (`default` for a click).
    Invoke(u32, String),
    /// Shows a notification.
    Toast { summary: String, body: String },
}
