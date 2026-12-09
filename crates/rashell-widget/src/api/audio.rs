//! Audio through PipeWire: devices, per-app streams, volumes.

use serde::{Deserialize, Serialize};

/// A sink (output) or source (input) device.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Device {
    /// PipeWire node id.
    pub id: u32,
    /// Stable node name, e.g. `alsa_output.pci-0000_00_1f.3.analog-stereo`.
    pub name: String,
    /// Human readable, e.g. `Built-in Audio Analog Stereo`.
    pub description: String,
    /// Perceived volume (cubic, like `wpctl`): 0 is silent, 1 is 100%, may exceed 1.
    pub volume: f32,
    pub muted: bool,
    pub is_default: bool,
}

/// What a stream does.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Direction {
    /// An application playing sound.
    Playback,
    /// An application recording (the microphone).
    Record,
}

/// An application's audio stream.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Stream {
    pub id: u32,
    pub direction: Direction,
    /// The application, e.g. `Firefox`.
    pub app: String,
    /// What it plays, e.g. a tab's title.
    pub title: String,
    pub volume: f32,
    pub muted: bool,
    /// Whether it is running (not corked or idle).
    pub active: bool,
    /// The device it goes to or comes from.
    pub device: Option<u32>,
}

/// Audio state.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Audio {
    /// Whether PipeWire is reachable.
    pub available: bool,
    pub sinks: Vec<Device>,
    pub sources: Vec<Device>,
    pub streams: Vec<Stream>,
    /// Applications using a camera right now.
    pub camera_users: Vec<String>,
    /// Applications capturing the screen right now.
    pub screen_users: Vec<String>,
}

impl Audio {
    pub fn default_sink(&self) -> Option<&Device> {
        self.sinks.iter().find(|d| d.is_default)
    }

    pub fn default_source(&self) -> Option<&Device> {
        self.sources.iter().find(|d| d.is_default)
    }

    /// Applications recording audio right now.
    pub fn mic_users(&self) -> Vec<&str> {
        let mut users: Vec<&str> =
            self.streams.iter().filter(|s| s.direction == Direction::Record && s.active).map(|s| s.app.as_str()).collect();
        users.dedup();
        users
    }
}

/// The spectrum of what plays, for visualizers: levels from 0 to 1, low
/// frequencies first (log spaced). Captured only while subscribed.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Spectrum {
    pub bars: Vec<f32>,
}

/// What a volume action applies to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Target {
    DefaultSink,
    DefaultSource,
    /// A device or stream, by id.
    Node(u32),
}

/// Audio actions.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum AudioAction {
    /// Sets the perceived volume (1.0 is 100%).
    SetVolume(Target, f32),
    /// Changes the volume by a step, e.g. `0.05`.
    ChangeVolume(Target, f32),
    SetMute(Target, bool),
    ToggleMute(Target),
    /// Makes a device the default sink or source.
    SetDefault(u32),
    /// Moves a stream to another device.
    MoveStream { stream: u32, device: u32 },
}
