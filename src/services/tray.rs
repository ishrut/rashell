//! The system tray: StatusNotifierItems over the session D-Bus.
//!
//! rashell serves `org.kde.StatusNotifierWatcher` when no other program
//! does; otherwise (another shell runs one) it registers as a host with
//! that watcher and reads its list of items. Items are polled for their
//! title, status, icon and menu. Menus follow `com.canonical.dbusmenu`.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crate::widgets::kit::api::tray::{MenuEntry, Tray, TrayIcon, TrayItem};
use zbus::blocking::{Connection, Proxy};
use zbus::zvariant::{OwnedObjectPath, OwnedValue, Value};

use super::{Kick, Shared};

const WATCHER: &str = "org.kde.StatusNotifierWatcher";
const WATCHER_PATH: &str = "/StatusNotifierWatcher";
const ITEM: &str = "org.kde.StatusNotifierItem";
const MENU: &str = "com.canonical.dbusmenu";

/// Items registered with our own watcher, as `service/path`.
#[derive(Clone, Default)]
struct Watcher(Arc<Mutex<Vec<String>>>);

#[zbus::interface(name = "org.kde.StatusNotifierWatcher")]
impl Watcher {
    fn register_status_notifier_item(&self, service: &str, #[zbus(header)] header: zbus::message::Header<'_>) {
        let sender = header.sender().map(|s| s.to_string()).unwrap_or_default();
        // some items pass their object path, others their bus name
        let item = if service.starts_with('/') { format!("{sender}{service}") } else { format!("{service}/StatusNotifierItem") };
        let mut items = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if !items.contains(&item) {
            crate::core::log::debug!("tray item {item}");
            items.push(item);
        }
    }

    fn register_status_notifier_host(&self, _service: &str) {}

    #[zbus(property)]
    fn registered_status_notifier_items(&self) -> Vec<String> {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    #[zbus(property)]
    fn is_status_notifier_host_registered(&self) -> bool {
        true
    }

    #[zbus(property)]
    fn protocol_version(&self) -> i32 {
        0
    }
}

/// `(bus name, object path)` of an item id.
fn split(id: &str) -> Option<(&str, &str)> {
    let slash = id.find('/')?;
    Some((&id[..slash], &id[slash..]))
}

/// Where the list of items comes from.
enum Source {
    /// Our own watcher.
    Own(Watcher, Connection),
    /// Another program's watcher.
    Other(Connection),
}

fn start() -> zbus::Result<Source> {
    let watcher = Watcher::default();
    let own = zbus::blocking::connection::Builder::session()?
        .serve_at(WATCHER_PATH, watcher.clone())?
        .name(WATCHER)?
        .replace_existing_names(false)
        .allow_name_replacements(false)
        .build();
    match own {
        Ok(conn) => {
            crate::core::log::info!("serving the tray watcher");
            Ok(Source::Own(watcher, conn))
        }
        Err(zbus::Error::NameTaken) => {
            let conn = Connection::session()?;
            let host = format!("org.kde.StatusNotifierHost-{}", std::process::id());
            conn.request_name(host.as_str())?;
            let _ = Proxy::new(&conn, WATCHER, WATCHER_PATH, WATCHER)?.call_method("RegisterStatusNotifierHost", &(host.as_str(),));
            crate::core::log::info!("using the tray watcher of another program");
            Ok(Source::Other(conn))
        }
        Err(e) => Err(e),
    }
}

pub fn run(shared: Shared, kick: Kick) {
    let source = match start() {
        Ok(source) => source,
        Err(e) => {
            crate::core::log::warn!("no tray: {e}");
            return;
        }
    };
    loop {
        let (conn, ids) = match &source {
            Source::Own(watcher, conn) => {
                // forget items whose program is gone
                let mut items = watcher.0.lock().unwrap_or_else(|e| e.into_inner());
                items.retain(|id| split(id).is_some_and(|(name, _)| has_owner(conn, name)));
                (conn, items.clone())
            }
            Source::Other(conn) => {
                let ids = Proxy::new(conn, WATCHER, WATCHER_PATH, WATCHER)
                    .and_then(|p| p.get_property::<Vec<String>>("RegisteredStatusNotifierItems"))
                    .unwrap_or_default();
                (conn, ids)
            }
        };
        let items = ids.iter().filter_map(|id| read_item(conn, id)).collect();
        shared.lock().tray = Tray { items };
        kick.wait(Duration::from_secs(2));
    }
}

fn has_owner(conn: &Connection, name: &str) -> bool {
    Proxy::new(conn, "org.freedesktop.DBus", "/org/freedesktop/DBus", "org.freedesktop.DBus")
        .and_then(|p| p.call::<_, _, bool>("NameHasOwner", &(name,)))
        .unwrap_or(false)
}

fn get<T: TryFrom<OwnedValue>>(props: &HashMap<String, OwnedValue>, key: &str) -> Option<T> {
    props.get(key).and_then(|v| v.try_clone().ok()).and_then(|v| T::try_from(v).ok())
}

/// ARGB32 (network byte order) pixmaps to straight RGBA, the largest one.
fn pixmap(pixmaps: Vec<(i32, i32, Vec<u8>)>) -> Option<TrayIcon> {
    let (w, h, data) = pixmaps.into_iter().filter(|(w, h, d)| *w > 0 && *h > 0 && d.len() == (*w * *h * 4) as usize).max_by_key(|(w, ..)| *w)?;
    let rgba = data.as_chunks::<4>().0.iter().flat_map(|p| [p[1], p[2], p[3], p[0]]).collect();
    Some(TrayIcon::Pixels { width: w as u32, height: h as u32, data: rgba })
}

fn read_item(conn: &Connection, id: &str) -> Option<TrayItem> {
    let (name, path) = split(id)?;
    let props: HashMap<String, OwnedValue> = Proxy::new(conn, name, path, "org.freedesktop.DBus.Properties").ok()?.call("GetAll", &(ITEM,)).ok()?;
    let string = |key: &str| get::<String>(&props, key).unwrap_or_default();
    let status = string("Status");
    let icon_name = if status == "NeedsAttention" { get::<String>(&props, "AttentionIconName").filter(|n| !n.is_empty()) } else { None }
        .or_else(|| get::<String>(&props, "IconName").filter(|n| !n.is_empty()));
    let icon = match icon_name {
        Some(name) => TrayIcon::Name { name, theme_path: get::<String>(&props, "IconThemePath").filter(|p| !p.is_empty()) },
        None => get::<Vec<(i32, i32, Vec<u8>)>>(&props, "IconPixmap").and_then(pixmap).unwrap_or(TrayIcon::None),
    };
    let tooltip = get::<(String, Vec<(i32, i32, Vec<u8>)>, String, String)>(&props, "ToolTip").map(|t| t.2).unwrap_or_default();
    let menu = get::<OwnedObjectPath>(&props, "Menu").filter(|p| p.as_str() != "/");
    Some(TrayItem {
        id: id.to_string(),
        app: string("Id"),
        title: string("Title"),
        tooltip,
        status,
        icon,
        has_menu: menu.is_some(),
        menu_only: get::<bool>(&props, "ItemIsMenu").unwrap_or(false),
    })
}

fn item_proxy<'a>(conn: &'a Connection, id: &'a str) -> Result<Proxy<'a>, String> {
    let (name, path) = split(id).ok_or("bad tray item")?;
    Proxy::new(conn, name, path, ITEM).map_err(|e| e.to_string())
}

/// Clicks an item: `Activate`, `SecondaryActivate`.
pub fn activate(id: &str, method: &str) -> Result<(), String> {
    let conn = Connection::session().map_err(|e| e.to_string())?;
    item_proxy(&conn, id)?.call_method(method, &(0i32, 0i32)).map(drop).map_err(|e| e.to_string())
}

pub fn scroll(id: &str, delta: i32) -> Result<(), String> {
    let conn = Connection::session().map_err(|e| e.to_string())?;
    item_proxy(&conn, id)?.call_method("Scroll", &(delta, "vertical")).map(drop).map_err(|e| e.to_string())
}

fn menu_proxy<'a>(conn: &'a Connection, id: &'a str) -> Result<Proxy<'a>, String> {
    let (name, _) = split(id).ok_or("bad tray item")?;
    let path: OwnedObjectPath = item_proxy(conn, id)?.get_property("Menu").map_err(|e| e.to_string())?;
    Proxy::new(conn, name.to_string(), path, MENU).map_err(|e| e.to_string())
}

/// The menu of an item.
pub fn menu(id: &str) -> Result<Vec<MenuEntry>, String> {
    let conn = Connection::session().map_err(|e| e.to_string())?;
    let proxy = menu_proxy(&conn, id)?;
    let _ = proxy.call_method("AboutToShow", &(0i32,));
    let reply = proxy.call_method("GetLayout", &(0i32, -1i32, Vec::<&str>::new())).map_err(|e| e.to_string())?;
    let body = reply.body();
    let (_revision, layout): (u32, Value) = body.deserialize().map_err(|e| e.to_string())?;
    Ok(parse_layout(&layout).map(|root| root.children).unwrap_or_default())
}

/// A layout node: `(id, properties, children)`.
fn parse_layout(value: &Value) -> Option<MenuEntry> {
    let value = match value {
        Value::Value(inner) => inner,
        other => other,
    };
    let Value::Structure(node) = value else { return None };
    let [Value::I32(id), Value::Dict(props), Value::Array(children)] = node.fields() else { return None };
    let props: HashMap<String, OwnedValue> = props
        .iter()
        .filter_map(|(key, value)| {
            let Value::Str(key) = key else { return None };
            // values are variants: unwrap them
            let value = match value {
                Value::Value(inner) => inner.as_ref(),
                other => other,
            };
            Some((key.to_string(), value.try_to_owned().ok()?))
        })
        .collect();
    if get::<bool>(&props, "visible") == Some(false) {
        return None;
    }
    let kind = get::<String>(&props, "type").unwrap_or_default();
    let toggle = get::<String>(&props, "toggle-type").filter(|t| !t.is_empty()).map(|_| get::<i32>(&props, "toggle-state") == Some(1));
    Some(MenuEntry {
        id: *id,
        // `_` marks the mnemonic letter
        label: get::<String>(&props, "label").unwrap_or_default().replace("__", "\u{1}").replace('_', "").replace('\u{1}', "_"),
        enabled: get::<bool>(&props, "enabled").unwrap_or(true),
        separator: kind == "separator",
        toggle,
        children: children.iter().filter_map(parse_layout).collect(),
    })
}

/// Clicks a menu entry.
pub fn menu_click(id: &str, entry: i32) -> Result<(), String> {
    let conn = Connection::session().map_err(|e| e.to_string())?;
    let proxy = menu_proxy(&conn, id)?;
    let time = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as u32).unwrap_or(0);
    proxy.call_method("Event", &(entry, "clicked", Value::I32(0), time)).map(drop).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn item_ids() {
        assert_eq!(split(":1.45/org/ayatana/NotificationItem/nm"), Some((":1.45", "/org/ayatana/NotificationItem/nm")));
        assert_eq!(split("org.kde.StatusNotifierItem-1-1/StatusNotifierItem"), Some(("org.kde.StatusNotifierItem-1-1", "/StatusNotifierItem")));
        assert_eq!(split("nope"), None);
    }

    #[test]
    fn pixmaps_become_rgba() {
        let icon = pixmap(vec![(1, 1, vec![255, 1, 2, 3]), (2, 1, vec![128, 10, 20, 30, 255, 0, 0, 0]), (3, 3, vec![0; 4])]);
        assert_eq!(icon, Some(TrayIcon::Pixels { width: 2, height: 1, data: vec![10, 20, 30, 128, 0, 0, 0, 255] }));
    }
}
