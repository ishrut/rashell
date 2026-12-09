//! Bluetooth through BlueZ.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Device {
    /// BlueZ object path, identifies the device in actions.
    pub path: String,
    pub name: String,
    /// BlueZ icon name, e.g. `audio-headset`, `input-mouse`.
    pub icon: Option<String>,
    pub connected: bool,
    pub paired: bool,
    pub trusted: bool,
    /// Battery percentage, when the device reports it.
    pub battery: Option<u8>,
}

/// Bluetooth state. Devices nearby are discovered while some widget
/// subscribes to [`BluetoothScan`](super::TopicKind::BluetoothScan).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Bluetooth {
    /// Whether BlueZ is reachable and has an adapter.
    pub available: bool,
    pub powered: bool,
    pub discovering: bool,
    /// Connected first, then paired, then by name.
    pub devices: Vec<Device>,
}

impl Bluetooth {
    pub fn connected(&self) -> impl Iterator<Item = &Device> {
        self.devices.iter().filter(|d| d.connected)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum BluetoothAction {
    SetPowered(bool),
    Connect(String),
    Disconnect(String),
    /// Pairs, trusts and connects a new device.
    Pair(String),
    SetTrusted(String, bool),
    /// Forgets a paired device.
    Remove(String),
}
