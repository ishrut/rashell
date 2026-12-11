//! Batteries (UPower) and the power profile (power-profiles-daemon), over
//! the system D-Bus.

use std::collections::HashMap;
use std::time::Duration;

use crate::widgets::kit::api::hardware::{Battery, Power};
use zbus::blocking::{Connection, Proxy};
use zbus::zvariant::{OwnedObjectPath, OwnedValue, Value};

use super::{Kick, Shared};

const UPOWER: &str = "org.freedesktop.UPower";
const PROFILES: &str = "net.hadess.PowerProfiles";
const PROFILES_PATH: &str = "/net/hadess/PowerProfiles";

pub fn run(shared: Shared, kick: Kick) {
    loop {
        let power = crate::core::dbus::system().ok().map(|c| read(&c)).unwrap_or_default();
        shared.lock().power = power;
        // UPower and power-profiles-daemon signals wake it on changes
        kick.wait(Duration::from_secs(60));
    }
}

fn get<T: TryFrom<OwnedValue>>(props: &HashMap<String, OwnedValue>, key: &str) -> Option<T> {
    props.get(key).and_then(|v| v.try_clone().ok()).and_then(|v| T::try_from(v).ok())
}

/// UPower's device `Type`.
fn kind(code: u32) -> &'static str {
    match code {
        2 => "battery",
        3 => "ups",
        5 => "mouse",
        6 => "keyboard",
        7 => "pda",
        8 => "phone",
        12 => "tablet",
        17 => "headset",
        18 => "speakers",
        19 => "headphones",
        21 => "gaming-input",
        23 => "pen",
        _ => "device",
    }
}

/// UPower's battery `State`.
fn state(code: u32) -> &'static str {
    match code {
        1 | 5 => "charging",
        2 | 6 => "discharging",
        3 => "empty",
        4 => "full",
        _ => "unknown",
    }
}

fn read(conn: &Connection) -> Power {
    let mut power = Power::default();
    if let Ok(upower) = Proxy::new(conn, UPOWER, "/org/freedesktop/UPower", UPOWER) {
        power.on_battery = upower.get_property("OnBattery").unwrap_or(false);
        let devices: Vec<OwnedObjectPath> = upower.call("EnumerateDevices", &()).unwrap_or_default();
        for path in devices {
            let Ok(props) = Proxy::new(conn, UPOWER, path.as_str(), "org.freedesktop.DBus.Properties")
                .and_then(|p| p.call::<_, _, HashMap<String, OwnedValue>>("GetAll", &("org.freedesktop.UPower.Device",)))
            else {
                continue;
            };
            let code = get::<u32>(&props, "Type").unwrap_or(0);
            // line power and devices without a battery
            if code == 1 || !get::<bool>(&props, "IsPresent").unwrap_or(true) || get::<f64>(&props, "Percentage").is_none() {
                continue;
            }
            let seconds = |key: &str| get::<i64>(&props, key).filter(|s| *s > 0).map(|s| s as u64);
            let model = get::<String>(&props, "Model").filter(|m| !m.is_empty());
            let native = get::<String>(&props, "NativePath").unwrap_or_default();
            power.batteries.push(Battery {
                name: model.unwrap_or(native),
                kind: kind(code).into(),
                percent: get::<f64>(&props, "Percentage").unwrap_or(0.0) as f32,
                state: state(get::<u32>(&props, "State").unwrap_or(0)).into(),
                time_to_empty: seconds("TimeToEmpty"),
                time_to_full: seconds("TimeToFull"),
                system: get::<bool>(&props, "PowerSupply").unwrap_or(false) && code == 2,
                capacity: get::<f64>(&props, "Capacity").filter(|c| *c > 0.0).map(|c| c as f32),
            });
        }
    }
    if let Ok(profiles) = Proxy::new(conn, PROFILES, PROFILES_PATH, PROFILES) {
        power.profile = profiles.get_property::<String>("ActiveProfile").ok();
        let list: Vec<HashMap<String, OwnedValue>> = profiles.get_property("Profiles").unwrap_or_default();
        power.profiles = list.iter().filter_map(|p| get::<String>(p, "Profile")).collect();
    }
    if let Ok(login) = Proxy::new(conn, "org.freedesktop.login1", "/org/freedesktop/login1", "org.freedesktop.login1.Manager") {
        power.can_hibernate = login.call::<_, _, String>("CanHibernate", &()).is_ok_and(|answer| answer == "yes");
    }
    power
}

pub fn set_profile(profile: &str) -> Result<(), String> {
    let conn = crate::core::dbus::system().map_err(|e| e.to_string())?;
    let proxy = Proxy::new(&conn, PROFILES, PROFILES_PATH, "org.freedesktop.DBus.Properties").map_err(|e| e.to_string())?;
    proxy.call_method("Set", &(PROFILES, "ActiveProfile", Value::from(profile))).map(drop).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes() {
        assert_eq!((kind(2), kind(5), kind(99)), ("battery", "mouse", "device"));
        assert_eq!((state(1), state(2), state(4), state(0)), ("charging", "discharging", "full", "unknown"));
    }

    /// `cargo test reads_power -- --ignored --nocapture`
    #[test]
    #[ignore = "needs the system bus"]
    fn reads_power() {
        println!("{:#?}", read(&Connection::system().unwrap()));
    }
}
