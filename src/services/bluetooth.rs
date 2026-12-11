//! BlueZ adapters and devices over the system D-Bus.

use std::collections::HashMap;
use std::time::Duration;

use zbus::blocking::{Connection, Proxy};
use zbus::zvariant::{OwnedObjectPath, OwnedValue, Value};

use super::{Kick, Shared};

type Props = HashMap<String, OwnedValue>;
type Objects = HashMap<OwnedObjectPath, HashMap<String, Props>>;

#[derive(Debug, Clone, Default)]
pub struct Bluetooth {
    pub available: bool,
    pub adapter: Option<String>,
    pub powered: bool,
    pub discovering: bool,
    pub devices: Vec<Device>,
}

#[derive(Debug, Clone)]
pub struct Device {
    pub path: String,
    pub name: String,
    pub connected: bool,
    pub paired: bool,
    pub trusted: bool,
    pub icon: Option<String>,
    pub battery: Option<u8>,
}

pub fn run(shared: Shared, kick: Kick) {
    // discovery this service started, stopped when nobody scans anymore
    let mut discovering = false;
    // one connection for the service's life: BlueZ stops a discovery when
    // the connection that started it closes
    let mut conn: Option<Connection> = None;
    loop {
        if conn.is_none() {
            conn = crate::core::dbus::system().ok();
            discovering = false;
        }
        let read = conn.as_ref().and_then(read);
        if read.is_none() {
            // BlueZ restarted, or isn't there: connect again next time
            conn = None;
        }
        let bluetooth = read.unwrap_or_default();
        let scan = {
            let scan = shared.wanted(super::Want::BluetoothScan);
            let mut status = shared.lock();
            status.bluetooth = bluetooth.clone();
            scan
        };
        if let (Some(adapter), Some(conn)) = (&bluetooth.adapter, &conn) {
            if scan && bluetooth.powered && !bluetooth.discovering {
                discovering = set_discovering(conn, adapter, true);
            } else if !scan && discovering {
                set_discovering(conn, adapter, false);
                discovering = false;
            }
        }
        kick.wait(Duration::from_secs(if scan { 2 } else { 5 }));
    }
}

fn get_bool(props: &Props, key: &str) -> bool {
    props.get(key).and_then(|v| bool::try_from(&**v).ok()).unwrap_or(false)
}

fn get_string(props: &Props, key: &str) -> Option<String> {
    props.get(key).and_then(|v| String::try_from(v.try_clone().ok()?).ok())
}

fn read(conn: &Connection) -> Option<Bluetooth> {
    let proxy = Proxy::new(conn, "org.bluez", "/", "org.freedesktop.DBus.ObjectManager").ok()?;
    let objects: Objects = proxy.call("GetManagedObjects", &()).ok()?;

    let mut bluetooth = Bluetooth { available: true, ..Default::default() };
    // the first adapter, sorted by path so the choice is stable
    let mut adapters: Vec<_> = objects.iter().filter_map(|(p, i)| Some((p, i.get("org.bluez.Adapter1")?))).collect();
    adapters.sort_by_key(|(p, _)| p.as_str().to_string());
    if let Some((path, props)) = adapters.first() {
        bluetooth.adapter = Some(path.as_str().to_string());
        bluetooth.powered = get_bool(props, "Powered");
        bluetooth.discovering = get_bool(props, "Discovering");
    }

    for (path, interfaces) in &objects {
        let Some(props) = interfaces.get("org.bluez.Device1") else { continue };
        let Some(name) = get_string(props, "Alias").or_else(|| get_string(props, "Name")) else { continue };
        // nearby devices that never said their name (beacons, phones in
        // passing) are only an address: not worth showing
        if !get_bool(props, "Paired") && get_string(props, "Name").is_none() {
            continue;
        }
        let battery = interfaces
            .get("org.bluez.Battery1")
            .and_then(|b| b.get("Percentage"))
            .and_then(|v| u8::try_from(&**v).ok());
        bluetooth.devices.push(Device {
            path: path.as_str().to_string(),
            name,
            connected: get_bool(props, "Connected"),
            paired: get_bool(props, "Paired"),
            trusted: get_bool(props, "Trusted"),
            icon: get_string(props, "Icon"),
            battery,
        });
    }
    bluetooth.devices.sort_by(|a, b| {
        b.connected.cmp(&a.connected).then(b.paired.cmp(&a.paired)).then(a.name.cmp(&b.name))
    });
    Some(bluetooth)
}

pub fn set_powered(adapter: &str, powered: bool) {
    let result = crate::core::dbus::system().and_then(|conn| {
        let proxy = Proxy::new(&conn, "org.bluez", adapter, "org.freedesktop.DBus.Properties")?;
        proxy.call_method("Set", &("org.bluez.Adapter1", "Powered", Value::from(powered)))?;
        Ok(())
    });
    if let Err(e) = result {
        crate::core::log::warn!("bluetooth power failed: {e}");
    }
}

/// Starts or stops looking for devices, on `conn`: the discovery lasts as
/// long as that connection. Returns whether it worked.
fn set_discovering(conn: &Connection, adapter: &str, discovering: bool) -> bool {
    let method = if discovering { "StartDiscovery" } else { "StopDiscovery" };
    let result = Proxy::new(conn, "org.bluez", adapter, "org.bluez.Adapter1").and_then(|proxy| proxy.call_method(method, &()).map(drop));
    if let Err(e) = &result {
        crate::core::log::warn!("bluetooth {method} failed: {e}");
    }
    result.is_ok()
}

/// Calls a method of a device, returning the error.
fn device_call(path: &str, method: &str) -> Result<(), String> {
    let conn = crate::core::dbus::system().map_err(|e| e.to_string())?;
    let proxy = Proxy::new(&conn, "org.bluez", path, "org.bluez.Device1").map_err(|e| e.to_string())?;
    proxy.call_method(method, &()).map(drop).map_err(|e| format!("bluetooth {method}: {e}"))
}

pub fn connect(path: &str) -> Result<(), String> {
    device_call(path, "Connect")
}

pub fn disconnect(path: &str) -> Result<(), String> {
    device_call(path, "Disconnect")
}

/// Pairs, trusts and connects a new device.
pub fn pair(path: &str) -> Result<(), String> {
    device_call(path, "Pair")?;
    set_trusted(path, true)?;
    device_call(path, "Connect")
}

pub fn set_trusted(path: &str, trusted: bool) -> Result<(), String> {
    let conn = crate::core::dbus::system().map_err(|e| e.to_string())?;
    let proxy = Proxy::new(&conn, "org.bluez", path, "org.freedesktop.DBus.Properties").map_err(|e| e.to_string())?;
    proxy.call_method("Set", &("org.bluez.Device1", "Trusted", Value::from(trusted))).map(drop).map_err(|e| e.to_string())
}

/// Forgets a device.
pub fn remove(adapter: &str, path: &str) -> Result<(), String> {
    let conn = crate::core::dbus::system().map_err(|e| e.to_string())?;
    let proxy = Proxy::new(&conn, "org.bluez", adapter, "org.bluez.Adapter1").map_err(|e| e.to_string())?;
    let device = zbus::zvariant::ObjectPath::try_from(path).map_err(|e| e.to_string())?;
    proxy.call_method("RemoveDevice", &(device,)).map(drop).map_err(|e| e.to_string())
}

/// Scans for 20 s with the running BlueZ and prints what it finds:
/// `cargo test scans_for_nearby_devices -- --ignored --nocapture`.
#[cfg(test)]
#[test]
#[ignore = "scans with the running BlueZ"]
fn scans_for_nearby_devices() {
    let shared = Shared::default();
    let (service, kick) = (shared.clone(), Kick::default());
    std::thread::spawn(move || run(service, kick));
    let start = std::time::Instant::now();
    while start.elapsed() < Duration::from_secs(20) {
        shared.ask(super::Want::BluetoothScan);
        std::thread::sleep(Duration::from_millis(500));
    }
    let bt = shared.lock().bluetooth.clone();
    let nearby: Vec<_> = bt.devices.iter().filter(|d| !d.paired).map(|d| d.name.clone()).collect();
    println!("discovering {}, {} devices, nearby and unpaired: {nearby:?}", bt.discovering, bt.devices.len());
    assert!(bt.discovering, "the adapter should be discovering");
}
