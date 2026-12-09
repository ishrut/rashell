//! Hardware state: keyboard, batteries and power profile, brightness.

use serde::{Deserialize, Serialize};

/// Keyboard layouts (from the compositor) and lock keys (from the LEDs).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Keyboard {
    /// Layout names, e.g. `English (US)`.
    pub layouts: Vec<String>,
    pub current: usize,
    pub caps_lock: bool,
    pub num_lock: bool,
    pub scroll_lock: bool,
}

impl Keyboard {
    /// The current layout's name.
    pub fn layout(&self) -> Option<&str> {
        self.layouts.get(self.current).map(String::as_str)
    }

    /// A short code for a layout name: `English (US)` → `us`, `German` → `de`.
    pub fn short(name: &str) -> String {
        if let (Some(open), Some(close)) = (name.find('('), name.find(')'))
            && open < close
        {
            return name[open + 1..close].to_lowercase();
        }
        let known = [("english", "en"), ("german", "de"), ("french", "fr"), ("spanish", "es"), ("italian", "it"), ("russian", "ru"), ("portuguese", "pt"), ("polish", "pl"), ("japanese", "ja"), ("swedish", "se")];
        let lower = name.to_lowercase();
        known.iter().find(|(n, _)| lower.starts_with(n)).map(|(_, c)| c.to_string()).unwrap_or_else(|| lower.chars().take(2).collect())
    }
}

/// A battery: the laptop's, or a peripheral's (mouse, headset, ...).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Battery {
    /// e.g. `BAT0` or the device's model.
    pub name: String,
    /// `battery`, `mouse`, `keyboard`, `headset`, `phone`, ...
    pub kind: String,
    pub percent: f32,
    /// `charging`, `discharging`, `full`, `empty` or `unknown`.
    pub state: String,
    /// Seconds until empty or full, when known.
    pub time_to_empty: Option<u64>,
    pub time_to_full: Option<u64>,
    /// Powers the machine (not a peripheral).
    pub system: bool,
    /// Health: what it holds when full, in percent of what it held new.
    pub capacity: Option<f32>,
}

/// Batteries and the power profile.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Power {
    pub batteries: Vec<Battery>,
    pub on_battery: bool,
    /// The active power profile (`power-saver`, `balanced`, `performance`).
    pub profile: Option<String>,
    pub profiles: Vec<String>,
    /// Whether logind can hibernate (swap and resume are set up).
    pub can_hibernate: bool,
}

impl Power {
    /// The machine's battery (the first system one).
    pub fn system(&self) -> Option<&Battery> {
        self.batteries.iter().find(|b| b.system)
    }
}

/// A display whose brightness can be changed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Display {
    /// Identifies it in actions: `backlight:<name>` or `ddc:<bus>`.
    pub id: String,
    pub name: String,
    pub percent: u8,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Brightness {
    pub displays: Vec<Display>,
    /// Software dimming below the lowest brightness, in percent.
    pub dim: u8,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum PowerAction {
    SetProfile(String),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum BrightnessAction {
    /// Sets a display (all displays with `None`) to a percentage.
    Set(Option<String>, u8),
    /// Changes by percentage points.
    Change(Option<String>, i8),
}
