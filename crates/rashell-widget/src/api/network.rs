//! Networks through NetworkManager.

use serde::{Deserialize, Serialize};

/// A network interface.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Device {
    /// Interface name, e.g. `wlan0`.
    pub name: String,
    /// `ethernet`, `wifi` or `other`.
    pub kind: String,
    /// `connected`, `connecting`, `disconnected`, `unavailable` or `unmanaged`.
    pub state: String,
    /// The active connection's name, empty without one.
    pub connection: String,
}

/// A wifi network (the strongest access point of an SSID).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AccessPoint {
    pub ssid: String,
    /// 0 to 100.
    pub signal: u8,
    pub secure: bool,
    /// Connected to it.
    pub in_use: bool,
    /// Its password is stored.
    pub saved: bool,
    /// 802.1X (enterprise): needs an identity and a password.
    pub enterprise: bool,
}

/// A VPN or other saved connection.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Connection {
    pub name: String,
    /// NetworkManager's type, e.g. `vpn`, `wireguard`, `802-11-wireless`.
    pub kind: String,
    pub active: bool,
}

/// Network state. Access points are only listed while some widget
/// subscribes to [`NetworkScan`](super::TopicKind::NetworkScan).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Network {
    /// Whether NetworkManager is reachable.
    pub available: bool,
    pub wifi_enabled: bool,
    pub devices: Vec<Device>,
    pub access_points: Vec<AccessPoint>,
    /// VPNs and WireGuard connections.
    pub vpns: Vec<Connection>,
    /// Whether a hotspot this machine runs is active.
    pub hotspot: bool,
    /// The result of the last connection attempt.
    pub message: Option<String>,
}

impl Network {
    /// The connected device to show, ethernet first.
    pub fn primary(&self) -> Option<&Device> {
        let connected = |kind: &str| self.devices.iter().find(|d| d.kind == kind && d.state == "connected");
        connected("ethernet").or_else(|| connected("wifi"))
    }

    /// Signal of the connected wifi network.
    pub fn wifi_signal(&self) -> Option<u8> {
        self.access_points.iter().find(|ap| ap.in_use).map(|ap| ap.signal)
    }
}

/// 802.1X (enterprise) wifi credentials.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Enterprise {
    /// `peap` or `ttls`.
    pub method: String,
    pub identity: String,
    pub password: String,
    /// Inner authentication, `mschapv2` by default.
    pub phase2: Option<String>,
}

/// Network actions.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum NetworkAction {
    SetWifi(bool),
    /// Connects to a wifi network. `password` for new secured networks.
    Connect { ssid: String, password: Option<String> },
    /// Connects to an 802.1X network.
    ConnectEnterprise { ssid: String, credentials: Enterprise },
    /// Disconnects an interface.
    Disconnect(String),
    /// Brings a saved connection (a VPN) up or down.
    SetConnection { name: String, active: bool },
    /// Starts a wifi hotspot, or stops it with `None`.
    Hotspot(Option<HotspotConfig>),
}

/// A hotspot to start.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HotspotConfig {
    pub ssid: String,
    pub password: String,
}
