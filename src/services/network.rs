//! NetworkManager state and actions over D-Bus.
//!
//! Talks to `org.freedesktop.NetworkManager` on the system bus directly
//! (no `nmcli`). Wifi passwords are handed to NetworkManager over the bus,
//! which only it can read.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use zbus::blocking::{Connection, Proxy};
use zbus::proxy::CacheProperties;
use zbus::zvariant::{OwnedObjectPath, OwnedValue, Value};

use super::{Kick, Shared};

const NM: &str = "org.freedesktop.NetworkManager";
const NM_PATH: &str = "/org/freedesktop/NetworkManager";
const DEVICE: &str = "org.freedesktop.NetworkManager.Device";
const WIRELESS: &str = "org.freedesktop.NetworkManager.Device.Wireless";
const ACCESS_POINT: &str = "org.freedesktop.NetworkManager.AccessPoint";
const ACTIVE: &str = "org.freedesktop.NetworkManager.Connection.Active";
const SETTINGS: &str = "org.freedesktop.NetworkManager.Settings";
const SETTINGS_PATH: &str = "/org/freedesktop/NetworkManager/Settings";
const CONNECTION: &str = "org.freedesktop.NetworkManager.Settings.Connection";

/// `NMDeviceType` values.
const TYPE_ETHERNET: u32 = 1;
const TYPE_WIFI: u32 = 2;
const TYPE_WIFI_P2P: u32 = 30;
const TYPE_LOOPBACK: u32 = 32;

/// `NMActiveConnectionState` values.
const ACTIVATED: u32 = 2;
const DEACTIVATED: u32 = 4;

/// How often access points are rescanned while the popup is open.
const SCAN_INTERVAL: Duration = Duration::from_secs(20);

#[derive(Debug, Clone, Default)]
pub struct Network {
    pub available: bool,
    pub devices: Vec<Device>,
    pub wifi_enabled: bool,
    pub access_points: Vec<AccessPoint>,
    /// Result of the last connection attempt, shown in the popup.
    pub message: Option<String>,
}

#[derive(Debug, Clone)]
pub struct Device {
    /// Interface name, e.g. `wlan0`.
    pub name: String,
    /// `ethernet`, `wifi` or `other`.
    pub kind: String,
    /// `connected`, `connecting`, `disconnected`, `unavailable` or `unmanaged`.
    pub state: String,
    /// Name of the active connection, empty when there is none.
    pub connection: String,
    path: OwnedObjectPath,
}

#[derive(Debug, Clone)]
pub struct AccessPoint {
    pub ssid: String,
    pub signal: u8,
    pub secure: bool,
    pub in_use: bool,
    pub saved: bool,
    /// The strongest access point of the network, and its device.
    path: OwnedObjectPath,
    device: OwnedObjectPath,
}

impl Network {
    /// The connected device to show in the bar, ethernet first.
    pub fn primary(&self) -> Option<&Device> {
        let connected = |kind: &str| self.devices.iter().find(|d| d.kind == kind && d.state == "connected");
        connected("ethernet").or_else(|| connected("wifi"))
    }

    pub fn wifi_signal(&self) -> Option<u8> {
        self.access_points.iter().find(|ap| ap.in_use).map(|ap| ap.signal)
    }
}

fn proxy<'a>(conn: &Connection, path: &'a str, interface: &'a str) -> zbus::Result<Proxy<'a>> {
    // properties are read once per refresh: no caching, no signal matches
    zbus::blocking::proxy::Builder::new(conn)
        .destination(NM)?
        .path(path)?
        .interface(interface)?
        .cache_properties(CacheProperties::No)
        .build()
}

pub fn run(shared: Shared, kick: Kick) {
    let mut conn = None;
    let mut last_scan: Option<Instant> = None;
    loop {
        if conn.is_none() {
            conn = Connection::system().ok();
        }
        let popup_open = shared.lock().popup_open;
        let mut network = match &conn {
            Some(conn) => read(conn).unwrap_or_else(|e| {
                crate::log::debug!("networkmanager: {e}");
                Network::default()
            }),
            None => Network::default(),
        };
        if let Some(conn) = &conn
            && popup_open
            && network.wifi_enabled
            && last_scan.is_none_or(|t| t.elapsed() >= SCAN_INTERVAL)
        {
            last_scan = Some(Instant::now());
            for device in network.devices.iter().filter(|d| d.kind == "wifi") {
                let options: HashMap<&str, Value> = HashMap::new();
                let _ = proxy(conn, device.path.as_str(), WIRELESS).and_then(|p| p.call_method("RequestScan", &(options,)));
            }
        }
        {
            let mut status = shared.lock();
            network.message = status.network.message.clone();
            status.network = network;
        }
        kick.wait(Duration::from_secs(if popup_open { 3 } else { 6 }));
    }
}

fn state_name(state: u32) -> &'static str {
    match state {
        100 => "connected",
        40..=90 => "connecting",
        30 | 110 | 120 => "disconnected",
        20 => "unavailable",
        _ => "unmanaged",
    }
}

fn read(conn: &Connection) -> zbus::Result<Network> {
    let nm = proxy(conn, NM_PATH, NM)?;
    let paths: Vec<OwnedObjectPath> = nm.call("GetDevices", &())?;
    let mut devices = Vec::new();
    for path in paths {
        let device = proxy(conn, path.as_str(), DEVICE)?;
        let kind: u32 = device.get_property("DeviceType")?;
        if kind == TYPE_LOOPBACK || kind == TYPE_WIFI_P2P {
            continue;
        }
        let active: OwnedObjectPath = device.get_property("ActiveConnection")?;
        let connection = if active.as_str() == "/" {
            String::new()
        } else {
            proxy(conn, active.as_str(), ACTIVE).and_then(|p| p.get_property("Id")).unwrap_or_default()
        };
        devices.push(Device {
            name: device.get_property("Interface")?,
            kind: match kind {
                TYPE_ETHERNET => "ethernet",
                TYPE_WIFI => "wifi",
                _ => "other",
            }
            .into(),
            state: state_name(device.get_property("State")?).into(),
            connection,
            path: path.clone(),
        });
    }
    let wifi_enabled: bool = nm.get_property("WirelessEnabled")?;
    let access_points = if wifi_enabled { access_points(conn, &devices).unwrap_or_default() } else { Vec::new() };
    Ok(Network { available: true, devices, wifi_enabled, access_points, message: None })
}

/// SSIDs of the saved wifi connections, with their settings paths.
fn saved_wifi(conn: &Connection) -> zbus::Result<Vec<(String, OwnedObjectPath)>> {
    let paths: Vec<OwnedObjectPath> = proxy(conn, SETTINGS_PATH, SETTINGS)?.call("ListConnections", &())?;
    let mut saved = Vec::new();
    for path in paths {
        let settings: HashMap<String, HashMap<String, OwnedValue>> = proxy(conn, path.as_str(), CONNECTION)?.call("GetSettings", &())?;
        let ssid = settings
            .get("802-11-wireless")
            .and_then(|w| w.get("ssid"))
            .and_then(|v| Vec::<u8>::try_from(v.try_clone().ok()?).ok());
        if let Some(ssid) = ssid {
            saved.push((String::from_utf8_lossy(&ssid).into_owned(), path));
        }
    }
    Ok(saved)
}

fn access_points(conn: &Connection, devices: &[Device]) -> zbus::Result<Vec<AccessPoint>> {
    let saved = saved_wifi(conn).unwrap_or_default();
    let mut list: Vec<AccessPoint> = Vec::new();
    for device in devices.iter().filter(|d| d.kind == "wifi") {
        let wireless = proxy(conn, device.path.as_str(), WIRELESS)?;
        let active: OwnedObjectPath = wireless.get_property("ActiveAccessPoint")?;
        let paths: Vec<OwnedObjectPath> = wireless.call("GetAllAccessPoints", &())?;
        for path in paths {
            let Ok(ap) = proxy(conn, path.as_str(), ACCESS_POINT) else { continue };
            let Ok(ssid) = ap.get_property::<Vec<u8>>("Ssid") else { continue };
            if ssid.is_empty() {
                continue;
            }
            let ssid = String::from_utf8_lossy(&ssid).into_owned();
            let signal: u8 = ap.get_property("Strength").unwrap_or(0);
            let flags: u32 = ap.get_property("Flags").unwrap_or(0);
            let wpa: u32 = ap.get_property("WpaFlags").unwrap_or(0);
            let rsn: u32 = ap.get_property("RsnFlags").unwrap_or(0);
            let entry = AccessPoint {
                in_use: path == active,
                saved: saved.iter().any(|(s, _)| *s == ssid),
                ssid,
                signal,
                secure: flags & 1 != 0 || wpa != 0 || rsn != 0,
                path: path.clone(),
                device: device.path.clone(),
            };
            // the same network is listed once per access point, keep the strongest
            match list.iter_mut().find(|a| a.ssid == entry.ssid) {
                Some(existing) => {
                    existing.in_use |= entry.in_use;
                    if entry.signal > existing.signal {
                        existing.signal = entry.signal;
                        existing.path = entry.path;
                        existing.device = entry.device;
                    }
                }
                None => list.push(entry),
            }
        }
    }
    list.sort_by(|a, b| b.in_use.cmp(&a.in_use).then(b.signal.cmp(&a.signal)));
    Ok(list)
}

fn report(what: &str, result: zbus::Result<()>) {
    if let Err(e) = result {
        crate::log::warn!("networkmanager {what}: {e}");
    }
}

pub fn set_wifi(enabled: bool) {
    report(
        "wifi radio",
        Connection::system().and_then(|conn| proxy(&conn, NM_PATH, NM)?.set_property("WirelessEnabled", enabled).map_err(Into::into)),
    );
}

pub fn disconnect(interface: &str) {
    report(
        "disconnect",
        Connection::system().and_then(|conn| {
            let network = read(&conn)?;
            let device = network.devices.iter().find(|d| d.name == interface).ok_or_else(|| zbus::Error::Failure(format!("no device {interface}")))?;
            proxy(&conn, device.path.as_str(), DEVICE)?.call_method("Disconnect", &())?;
            Ok(())
        }),
    );
}

/// Connects to a wifi network and waits for the result, returns a message
/// describing it.
pub fn connect(ap: &AccessPoint, password: Option<&str>) -> String {
    match try_connect(ap, password) {
        Ok(message) => message,
        Err(e) => format!("{}: {e}", ap.ssid),
    }
}

fn try_connect(ap: &AccessPoint, password: Option<&str>) -> zbus::Result<String> {
    let conn = Connection::system()?;
    let nm = proxy(&conn, NM_PATH, NM)?;
    let saved = saved_wifi(&conn)?.into_iter().find(|(ssid, _)| *ssid == ap.ssid).map(|(_, path)| path);
    let active: OwnedObjectPath = match (saved, password) {
        // a saved network: activate it, with the new password if one was typed
        (Some(path), password) => {
            if let Some(password) = password {
                let settings_proxy = proxy(&conn, path.as_str(), CONNECTION)?;
                let mut settings: HashMap<String, HashMap<String, OwnedValue>> = settings_proxy.call("GetSettings", &())?;
                let security = settings.entry("802-11-wireless-security".into()).or_default();
                security.insert("key-mgmt".into(), Value::from("wpa-psk").try_into()?);
                security.insert("psk".into(), Value::from(password).try_into()?);
                settings_proxy.call_method("Update", &(settings,))?;
            }
            nm.call("ActivateConnection", &(path, &ap.device, &ap.path))?
        }
        // a new network: NetworkManager fills in the rest from the access point
        (None, password) => {
            let mut settings: HashMap<&str, HashMap<&str, Value>> = HashMap::new();
            if let Some(password) = password {
                let security = settings.entry("802-11-wireless-security").or_default();
                security.insert("key-mgmt", Value::from("wpa-psk"));
                security.insert("psk", Value::from(password));
            }
            let (_, active): (OwnedObjectPath, OwnedObjectPath) =
                nm.call("AddAndActivateConnection", &(settings, &ap.device, &ap.path))?;
            active
        }
    };

    // activation runs in the background: wait for its outcome
    let deadline = Instant::now() + Duration::from_secs(30);
    while Instant::now() < deadline {
        let state = proxy(&conn, active.as_str(), ACTIVE).and_then(|p| p.get_property::<u32>("State"));
        match state {
            Ok(ACTIVATED) => return Ok(format!("connected to {}", ap.ssid)),
            // the active connection object disappears when activation fails
            Ok(DEACTIVATED) | Err(_) => {
                let hint = if ap.secure { " (wrong password?)" } else { "" };
                return Ok(format!("{}: connection failed{hint}", ap.ssid));
            }
            Ok(_) => std::thread::sleep(Duration::from_millis(300)),
        }
    }
    Ok(format!("{}: still connecting", ap.ssid))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Reads the real NetworkManager state, without changing anything:
    /// `cargo test reads_networkmanager -- --ignored --nocapture`.
    #[test]
    #[ignore = "needs NetworkManager on the system bus"]
    fn reads_networkmanager() {
        let conn = Connection::system().unwrap();
        let network = read(&conn).unwrap();
        assert!(network.available);
        for d in &network.devices {
            println!("device {} {} {} {:?}", d.name, d.kind, d.state, d.connection);
        }
        println!("wifi enabled {}, primary {:?}", network.wifi_enabled, network.primary().map(|d| &d.name));
        for ap in network.access_points.iter().take(5) {
            println!("ap {:?} {}% secure={} in_use={} saved={}", ap.ssid, ap.signal, ap.secure, ap.in_use, ap.saved);
        }
    }

    #[test]
    fn device_states_map_to_names() {
        assert_eq!(state_name(100), "connected");
        assert_eq!(state_name(50), "connecting");
        assert_eq!(state_name(30), "disconnected");
        assert_eq!(state_name(20), "unavailable");
        assert_eq!(state_name(10), "unmanaged");
    }
}
