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
    pub battery: Option<u8>,
}

impl Bluetooth {
    pub fn connected(&self) -> impl Iterator<Item = &Device> {
        self.devices.iter().filter(|d| d.connected)
    }
}

pub fn run(shared: Shared, kick: Kick) {
    loop {
        let bluetooth = Connection::system().ok().and_then(|c| read(&c)).unwrap_or_default();
        let popup_open = {
            let mut status = shared.lock();
            status.bluetooth = bluetooth;
            status.popup_open
        };
        kick.wait(Duration::from_secs(if popup_open { 2 } else { 5 }));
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
        let battery = interfaces
            .get("org.bluez.Battery1")
            .and_then(|b| b.get("Percentage"))
            .and_then(|v| u8::try_from(&**v).ok());
        bluetooth.devices.push(Device {
            path: path.as_str().to_string(),
            name,
            connected: get_bool(props, "Connected"),
            paired: get_bool(props, "Paired"),
            battery,
        });
    }
    bluetooth.devices.sort_by(|a, b| {
        b.connected.cmp(&a.connected).then(b.paired.cmp(&a.paired)).then(a.name.cmp(&b.name))
    });
    Some(bluetooth)
}

fn call(path: &str, interface: &str, method: &str) {
    let result = Connection::system().and_then(|conn| {
        let proxy = Proxy::new(&conn, "org.bluez", path, interface)?;
        proxy.call_method(method, &())?;
        Ok(())
    });
    if let Err(e) = result {
        eprintln!("rashell: bluetooth {method} failed: {e}");
    }
}

pub fn set_powered(adapter: &str, powered: bool) {
    let result = Connection::system().and_then(|conn| {
        let proxy = Proxy::new(&conn, "org.bluez", adapter, "org.freedesktop.DBus.Properties")?;
        proxy.call_method("Set", &("org.bluez.Adapter1", "Powered", Value::from(powered)))?;
        Ok(())
    });
    if let Err(e) = result {
        eprintln!("rashell: bluetooth power failed: {e}");
    }
}

pub fn set_discovering(adapter: &str, discovering: bool) {
    call(adapter, "org.bluez.Adapter1", if discovering { "StartDiscovery" } else { "StopDiscovery" });
}

/// Connects a device, pairing it first when needed.
pub fn toggle_connection(device: &Device) {
    if device.connected {
        call(&device.path, "org.bluez.Device1", "Disconnect");
    } else {
        if !device.paired {
            call(&device.path, "org.bluez.Device1", "Pair");
        }
        call(&device.path, "org.bluez.Device1", "Connect");
    }
}
