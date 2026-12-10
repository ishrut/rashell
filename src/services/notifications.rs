//! Client side of the notification center: reads the history kept by
//! `rashell notifyd` through its `dev.rashell.Notifications` interface.

use std::time::Duration;

use zbus::blocking::{Connection, Proxy};

use super::{Kick, Shared};

pub const BUS: &str = "org.freedesktop.Notifications";
pub const PATH: &str = "/org/freedesktop/Notifications";
pub const CENTER: &str = "dev.rashell.Notifications";

/// `(id, app, summary, body, unix time, urgency, actions, icon)`, the
/// body without markup and the icon empty when there is none.
pub type Wire = (u32, String, String, String, i64, u8, Vec<(String, String)>, String);

#[derive(Debug, Clone, Default)]
pub struct Center {
    /// Whether `rashell notifyd` is running.
    pub available: bool,
    pub dnd: bool,
    pub dnd_until: Option<i64>,
    pub history: Vec<Entry>,
}

#[derive(Debug, Clone)]
pub struct Entry {
    pub id: u32,
    pub app: String,
    pub summary: String,
    pub body: String,
    pub time: i64,
    pub urgency: u8,
    pub actions: Vec<(String, String)>,
    pub icon: Option<String>,
}

pub fn run(shared: Shared, kick: Kick) {
    let Ok(conn) = Connection::session() else { return };
    loop {
        let center = read(&conn).unwrap_or_default();
        shared.lock().notifications = center;
        kick.wait(Duration::from_secs(1));
    }
}

fn read(conn: &Connection) -> Option<Center> {
    let proxy = Proxy::new(conn, BUS, PATH, CENTER).ok()?;
    let history: Vec<Wire> = proxy.call("History", &()).ok()?;
    let dnd: bool = proxy.call("Dnd", &()).ok()?;
    let until: i64 = proxy.call("DndUntil", &()).unwrap_or(0);
    let history = history
        .into_iter()
        .map(|(id, app, summary, body, time, urgency, actions, icon)| Entry { id, app, summary, body, time, urgency, actions, icon: Some(icon).filter(|i| !i.is_empty()) })
        .collect();
    Some(Center { available: true, dnd, dnd_until: (until > 0).then_some(until), history })
}

fn call<B: serde::Serialize + zbus::zvariant::DynamicType>(method: &str, body: &B) {
    let result = Connection::session().and_then(|conn| {
        Proxy::new(&conn, BUS, PATH, CENTER)?.call_method(method, body)?;
        Ok(())
    });
    if let Err(e) = result {
        crate::core::log::warn!("notifications {method} failed: {e}");
    }
}

/// Sends a notification to whichever daemon serves them.
pub fn notify(summary: &str, body: &str, urgency: u8) {
    let result = Connection::session().and_then(|conn| {
        let hints: std::collections::HashMap<&str, zbus::zvariant::Value> = [("urgency", zbus::zvariant::Value::U8(urgency))].into();
        Proxy::new(&conn, BUS, PATH, BUS)?.call_method("Notify", &("rashell", 0u32, "battery-low", summary, body, Vec::<&str>::new(), hints, -1i32))?;
        Ok(())
    });
    if let Err(e) = result {
        crate::core::log::warn!("notification \"{summary}\" failed: {e}");
    }
}

/// Runs an action of a notification.
pub fn invoke(id: u32, key: &str) {
    call("Invoke", &(id, key));
}

/// Do not disturb for `minutes`.
pub fn dnd_for(minutes: u32) {
    call("DndFor", &(minutes,));
}

/// Do not disturb until the next `hour:minute`.
pub fn dnd_until(hour: u32, minute: u32) {
    dnd_for(crate::notifyd::minutes_until(hour, minute).max(1));
}

fn call_returning(method: &str, body: &(impl serde::Serialize + zbus::zvariant::DynamicType)) -> Result<u32, String> {
    let conn = Connection::session().map_err(|e| e.to_string())?;
    let proxy = Proxy::new(&conn, BUS, PATH, CENTER).map_err(|e| e.to_string())?;
    proxy.call(method, body).map_err(|e| format!("the notification daemon is not running ({e})"))
}

/// Runs an action (`default` when empty) of the latest notification, returns its id.
pub fn invoke_last(key: &str) -> Result<u32, String> {
    call_returning("InvokeLast", &(key,))
}

/// Dismisses the latest notification, returns its id.
pub fn dismiss_last() -> Result<u32, String> {
    call_returning("DismissLast", &())
}

pub fn dismiss(id: u32) {
    call("Dismiss", &(id,));
}

pub fn clear() {
    call("Clear", &());
}

/// Whether do not disturb is on, `None` when the notification daemon of
/// rashell is not running.
pub fn dnd() -> Option<bool> {
    let conn = Connection::session().ok()?;
    Proxy::new(&conn, BUS, PATH, CENTER).ok()?.call("Dnd", &()).ok()
}

pub fn set_dnd(dnd: bool) {
    call("SetDnd", &(dnd,));
}
