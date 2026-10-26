//! NetworkManager state through `nmcli`.

use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;
use std::time::Duration;

use super::{Kick, Shared};
use crate::ui::output;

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
    pub name: String,
    pub kind: String,
    pub state: String,
    pub connection: String,
}

#[derive(Debug, Clone)]
pub struct AccessPoint {
    pub ssid: String,
    pub signal: u8,
    pub secure: bool,
    pub in_use: bool,
    pub saved: bool,
}

impl Network {
    /// The connected device to show in the bar, ethernet first.
    pub fn primary(&self) -> Option<&Device> {
        let connected = |kind: &str| {
            self.devices.iter().find(|d| d.kind == kind && d.state == "connected")
        };
        connected("ethernet").or_else(|| connected("wifi"))
    }

    pub fn wifi_signal(&self) -> Option<u8> {
        self.access_points.iter().find(|ap| ap.in_use).map(|ap| ap.signal)
    }
}

pub fn run(shared: Shared, kick: Kick) {
    loop {
        let mut network = read();
        let popup_open = {
            let mut status = shared.lock();
            network.message = status.network.message.clone();
            let open = status.popup_open;
            status.network = network;
            open
        };
        kick.wait(Duration::from_secs(if popup_open { 3 } else { 6 }));
    }
}

/// Splits a line of `nmcli -t` output, where `:` separates fields and is
/// escaped as `\:` inside values.
fn fields(line: &str) -> Vec<String> {
    let mut out = vec![String::new()];
    let mut chars = line.chars();
    while let Some(c) = chars.next() {
        match c {
            '\\' => out.last_mut().unwrap().extend(chars.next()),
            ':' => out.push(String::new()),
            c => out.last_mut().unwrap().push(c),
        }
    }
    out
}

fn read() -> Network {
    let Some(text) = output("nmcli", &["-t", "-f", "DEVICE,TYPE,STATE,CONNECTION", "device", "status"]) else {
        return Network::default();
    };
    let devices: Vec<Device> = text
        .lines()
        .map(fields)
        .filter(|f| f.len() >= 4 && f[1] != "loopback" && !f[1].starts_with("wifi-p2p"))
        .map(|f| Device {
            name: f[0].clone(),
            kind: f[1].clone(),
            state: f[2].split(' ').next().unwrap_or("").to_string(),
            connection: f[3].clone(),
        })
        .collect();

    let wifi_enabled = output("nmcli", &["-t", "radio", "wifi"]).is_some_and(|s| s.trim() == "enabled");
    let has_wifi = devices.iter().any(|d| d.kind == "wifi");
    let access_points = if has_wifi && wifi_enabled { access_points() } else { Vec::new() };
    Network { available: true, devices, wifi_enabled, access_points, message: None }
}

fn access_points() -> Vec<AccessPoint> {
    let saved: Vec<String> = output("nmcli", &["-t", "-f", "NAME,TYPE", "connection", "show"])
        .unwrap_or_default()
        .lines()
        .map(fields)
        .filter(|f| f.len() >= 2 && f[1].contains("wireless"))
        .map(|f| f[0].clone())
        .collect();
    let text = output("nmcli", &["-t", "-f", "IN-USE,SSID,SIGNAL,SECURITY", "device", "wifi", "list"]).unwrap_or_default();
    let mut list: Vec<AccessPoint> = Vec::new();
    for f in text.lines().map(fields).filter(|f| f.len() >= 4 && !f[1].is_empty()) {
        let ap = AccessPoint {
            in_use: f[0] == "*",
            saved: saved.contains(&f[1]),
            ssid: f[1].clone(),
            signal: f[2].parse().unwrap_or(0),
            secure: !f[3].is_empty() && f[3] != "--",
        };
        // the same network is listed once per access point, keep the strongest
        match list.iter_mut().find(|a| a.ssid == ap.ssid) {
            Some(existing) => {
                existing.in_use |= ap.in_use;
                existing.signal = existing.signal.max(ap.signal);
            }
            None => list.push(ap),
        }
    }
    list.sort_by(|a, b| b.in_use.cmp(&a.in_use).then(b.signal.cmp(&a.signal)));
    list
}

pub fn set_wifi(enabled: bool) {
    output("nmcli", &["radio", "wifi", if enabled { "on" } else { "off" }]);
}

pub fn disconnect(device: &str) {
    output("nmcli", &["device", "disconnect", device]);
}

/// Connects to a wifi network, returns a message describing the result.
///
/// The password is handed to nmcli through a private file rather than the
/// command line, where other users could read it.
pub fn connect(ap: &AccessPoint, password: Option<&str>) -> String {
    let result = if ap.saved && password.is_none() {
        std::process::Command::new("nmcli").args(["connection", "up", "id", &ap.ssid]).output()
    } else if let Some(password) = password {
        let path = crate::config::runtime_dir().join(format!("rashell-wifi-{}", std::process::id()));
        let written = std::fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .open(&path)
            .and_then(|mut f| writeln!(f, "802-11-wireless-security.psk:{password}"));
        if let Err(e) = written {
            return format!("could not store the password: {e}");
        }
        // create the profile without the secret, then activate it with the file
        if !ap.saved {
            let _ = std::process::Command::new("nmcli")
                .args(["connection", "add", "type", "wifi", "con-name", &ap.ssid, "ssid", &ap.ssid])
                .args(["wifi-sec.key-mgmt", "wpa-psk", "wifi-sec.psk-flags", "0"])
                .output();
        }
        let result = std::process::Command::new("nmcli")
            .args(["connection", "up", "id", &ap.ssid, "passwd-file"])
            .arg(&path)
            .output();
        let _ = std::fs::remove_file(&path);
        result
    } else {
        std::process::Command::new("nmcli").args(["device", "wifi", "connect", &ap.ssid]).output()
    };
    match result {
        Ok(out) if out.status.success() => format!("connected to {}", ap.ssid),
        Ok(out) => {
            let err = String::from_utf8_lossy(&out.stderr);
            let err = err.lines().last().unwrap_or("failed").trim_start_matches("Error: ");
            format!("{}: {err}", ap.ssid)
        }
        Err(e) => format!("nmcli: {e}"),
    }
}
