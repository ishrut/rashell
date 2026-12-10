//! Widgets: what the bar, popups, the desktop and the launcher show.
//!
//! Each widget is a module here, written with the toolkit in [`kit`]: a type
//! implementing [`kit::RashellWidget`] and its [`Meta`] (name, surfaces,
//! params defaults). [`WIDGETS`] lists them all. To add one, write the module,
//! add it to the list, and give it a `draws_at_any_size` test with
//! [`kit::testing::Harness`].
//!
//! The [`host`] runs every widget instance on its own thread: a widget that
//! panics restarts, one that hangs keeps its last frame on the bar and is
//! marked by a watchdog. [`state`] serves the widgets the shell's state and
//! performs their actions.
//!
//! In the configuration, `[widgets.<name>]` sets a widget's params, and
//! `widget = "<other>"` there makes `<name>` an instance of another widget
//! (e.g. several `command` widgets with their own params).

pub mod host;
pub mod preview;
pub mod kit;
pub mod state;
pub use state::lock_led;

pub mod battery;
pub mod big_clock;
pub mod bluetooth;
pub mod brightness;
pub mod caffeine;
pub mod clipboard;
pub mod clock;
pub mod color_picker;
pub mod command;
pub mod control;
pub mod dark_mode;
pub mod dock;
pub mod keyboard;
pub mod launcher;
pub mod lyrics;
pub mod network;
pub mod night_light;
pub mod notes;
pub mod notifications;
pub mod player;
pub mod pomodoro;
pub mod power_profile;
pub mod power;
pub mod privacy;
pub mod recorder;
pub mod screenshot;
pub mod spacer;
pub mod sysmon;
pub mod taskbar;
pub mod text;
pub mod tray;
pub mod visualizer;
pub mod volume;
pub mod vpn;
pub mod weather;
pub mod window;
pub mod windows;
pub mod workspaces;

use serde_json::Value;

use crate::core::config::Config;
use kit::runtime::{self, Setup, Started};

pub use host::{Host, Provider, Results, Status, SurfaceHandle};

/// What the shell knows of a widget before running it.
pub struct Meta {
    /// The name it has in the configuration (`left = ["clock"]`).
    pub name: &'static str,
    /// Where it can be shown: `"bar"`, `"popup"`, `"desktop"`; none for a
    /// launcher provider only.
    pub surfaces: &'static [&'static str],
    /// Set for launcher providers.
    pub launcher: Option<LauncherMeta>,
    /// Its params' defaults, as TOML; `[widgets.<name>]` overrides them.
    pub params: &'static str,
}

/// A launcher provider's prefix (`=` for calc) and whether it answers
/// queries without it; `[widgets.<name>] prefix`/`global` override them.
pub struct LauncherMeta {
    pub prefix: Option<&'static str>,
    pub global: Option<bool>,
}

/// A widget of [`WIDGETS`].
pub struct Entry {
    pub meta: Meta,
    pub start: fn(Setup) -> Result<Started, String>,
}

/// Every widget.
pub const WIDGETS: &[Entry] = &[
    Entry { meta: crate::launcher::providers::apps::META, start: runtime::start::<crate::launcher::providers::apps::Apps> },
    Entry { meta: battery::META, start: runtime::start::<battery::BatteryWidget> },
    Entry { meta: big_clock::META, start: runtime::start::<big_clock::BigClock> },
    Entry { meta: bluetooth::META, start: runtime::start::<bluetooth::BluetoothWidget> },
    Entry { meta: brightness::META, start: runtime::start::<brightness::BrightnessWidget> },
    Entry { meta: caffeine::META, start: runtime::start::<caffeine::Caffeine> },
    Entry { meta: crate::launcher::providers::calc::META, start: runtime::start::<crate::launcher::providers::calc::Calc> },
    Entry { meta: clipboard::META, start: runtime::start::<clipboard::ClipboardWidget> },
    Entry { meta: clock::META, start: runtime::start::<clock::Clock> },
    Entry { meta: color_picker::META, start: runtime::start::<color_picker::ColorPicker> },
    Entry { meta: command::META, start: runtime::start::<command::CommandWidget> },
    Entry { meta: control::META, start: runtime::start::<control::ControlCenter> },
    Entry { meta: dark_mode::META, start: runtime::start::<dark_mode::DarkMode> },
    Entry { meta: dock::META, start: runtime::start::<dock::Dock> },
    Entry { meta: crate::launcher::providers::emoji::META, start: runtime::start::<crate::launcher::providers::emoji::Emoji> },
    Entry { meta: crate::launcher::providers::files::META, start: runtime::start::<crate::launcher::providers::files::Files> },
    Entry { meta: keyboard::META, start: runtime::start::<keyboard::KeyboardWidget> },
    Entry { meta: launcher::META, start: runtime::start::<launcher::Launcher> },
    Entry { meta: crate::launcher::providers::list::META, start: runtime::start::<crate::launcher::providers::list::List> },
    Entry { meta: lyrics::META, start: runtime::start::<lyrics::LyricsWidget> },
    Entry { meta: network::META, start: runtime::start::<network::NetworkWidget> },
    Entry { meta: night_light::META, start: runtime::start::<night_light::NightLight> },
    Entry { meta: notes::META, start: runtime::start::<notes::Notes> },
    Entry { meta: notifications::META, start: runtime::start::<notifications::Center> },
    Entry { meta: player::META, start: runtime::start::<player::Player> },
    Entry { meta: pomodoro::META, start: runtime::start::<pomodoro::Pomodoro> },
    Entry { meta: power_profile::META, start: runtime::start::<power_profile::PowerProfile> },
    Entry { meta: power::META, start: runtime::start::<power::Power> },
    Entry { meta: privacy::META, start: runtime::start::<privacy::Privacy> },
    Entry { meta: recorder::META, start: runtime::start::<recorder::Recorder> },
    Entry { meta: crate::launcher::providers::run::META, start: runtime::start::<crate::launcher::providers::run::Run> },
    Entry { meta: screenshot::META, start: runtime::start::<screenshot::Screenshot> },
    Entry { meta: spacer::META, start: runtime::start::<spacer::Spacer> },
    Entry { meta: crate::launcher::providers::ssh::META, start: runtime::start::<crate::launcher::providers::ssh::Ssh> },
    Entry { meta: sysmon::META, start: runtime::start::<sysmon::Sysmon> },
    Entry { meta: taskbar::META, start: runtime::start::<taskbar::Taskbar> },
    Entry { meta: text::META, start: runtime::start::<text::Text> },
    Entry { meta: tray::META, start: runtime::start::<tray::TrayWidget> },
    Entry { meta: visualizer::META, start: runtime::start::<visualizer::Visualizer> },
    Entry { meta: volume::META, start: runtime::start::<volume::Volume> },
    Entry { meta: vpn::META, start: runtime::start::<vpn::Vpn> },
    Entry { meta: crate::launcher::providers::wallpapers::META, start: runtime::start::<crate::launcher::providers::wallpapers::Wallpapers> },
    Entry { meta: weather::META, start: runtime::start::<weather::Weather> },
    Entry { meta: crate::launcher::providers::web::META, start: runtime::start::<crate::launcher::providers::web::Web> },
    Entry { meta: window::META, start: runtime::start::<window::Window> },
    Entry { meta: windows::META, start: runtime::start::<windows::Windows> },
    Entry { meta: workspaces::META, start: runtime::start::<workspaces::Workspaces> },
];

/// Keys of `[widgets.<name>]` that are not params.
pub const RESERVED_KEYS: [&str; 9] = ["widget", "max_width", "on_click", "on_right_click", "on_middle_click", "on_scroll_up", "on_scroll_down", "prefix", "global"];

/// A widget instance found by name: `name` runs widget `entry`.
#[derive(Clone)]
pub struct Source {
    /// The instance's name (the key in the bar's module lists).
    pub name: String,
    pub entry: &'static Entry,
}

impl PartialEq for Source {
    fn eq(&self, other: &Self) -> bool {
        self.name == other.name && std::ptr::eq(self.entry, other.entry)
    }
}

impl std::fmt::Debug for Source {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} ({})", self.name, self.entry.meta.name)
    }
}

/// Copies a cell a widget drew into a window of the shell. A background
/// the widget left unset shows the window's own (the bar's, a popup's)
/// rather than replacing it with the terminal default.
pub fn blit(dst: &mut ratatui::buffer::Cell, src: &ratatui::buffer::Cell) {
    let bg = dst.bg;
    *dst = src.clone();
    if src.bg == ratatui::style::Color::Reset {
        dst.bg = bg;
    }
}

/// The widget of [`WIDGETS`] called `name`.
pub fn entry(name: &str) -> Option<&'static Entry> {
    WIDGETS.iter().find(|e| e.meta.name == name)
}

/// Finds the widget instance `name`: a widget, or an instance of one
/// (`widget = "<other>"`).
pub fn resolve(name: &str, config: &Config) -> Option<Source> {
    let base = config.widgets.get(name).and_then(|e| e.widget.as_deref()).unwrap_or(name);
    Some(Source { name: name.into(), entry: entry(base)? })
}

/// Every widget and configured instance, by name.
pub fn all(config: &Config) -> Vec<Source> {
    let mut names: Vec<String> = config.widgets.keys().cloned().chain(WIDGETS.iter().map(|e| e.meta.name.to_string())).collect();
    names.sort();
    names.dedup();
    names.into_iter().filter_map(|n| resolve(&n, config)).collect()
}

/// The params of a widget instance as JSON: its widget's defaults,
/// overridden by `[widgets.<name>]` (without the reserved keys).
pub fn params(name: &str, meta: &Meta, config: &Config) -> String {
    let mut params: toml::Table = toml::from_str(meta.params).unwrap_or_default();
    if let Some(entry) = config.widgets.get(name) {
        for (key, value) in &entry.params {
            if !RESERVED_KEYS.contains(&key.as_str()) {
                params.insert(key.clone(), value.clone());
            }
        }
    }
    serde_json::to_string(&serde_json::to_value(params).unwrap_or(Value::Null)).unwrap_or_else(|_| "{}".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unset_backgrounds_show_the_window() {
        use ratatui::buffer::Cell;
        use ratatui::style::Color;
        let mut dst = Cell::new("x");
        dst.bg = Color::Rgb(1, 2, 3);
        let mut src = Cell::new("a");
        src.fg = Color::Red;
        blit(&mut dst, &src);
        assert_eq!((dst.symbol(), dst.fg, dst.bg), ("a", Color::Red, Color::Rgb(1, 2, 3)));
        // a background the widget chose wins
        src.bg = Color::Blue;
        blit(&mut dst, &src);
        assert_eq!(dst.bg, Color::Blue);
    }

    #[test]
    fn widgets_resolve() {
        let config = Config::default();
        for name in ["clock", "workspaces", "windows", "launcher", "command", "volume", "network", "bluetooth", "player", "clipboard", "notifications", "power"] {
            let source = resolve(name, &config).unwrap_or_else(|| panic!("{name}"));
            assert_eq!(source.entry.meta.name, name);
        }
        assert!(resolve("no-such-widget", &config).is_none());
    }

    #[test]
    fn every_widget_is_listed_once_with_valid_defaults() {
        let mut names: Vec<&str> = WIDGETS.iter().map(|e| e.meta.name).collect();
        let count = names.len();
        names.sort();
        names.dedup();
        assert_eq!(names.len(), count, "a name is listed twice");
        for entry in WIDGETS {
            assert!(toml::from_str::<toml::Table>(entry.meta.params).is_ok(), "params of {}", entry.meta.name);
            for surface in entry.meta.surfaces {
                assert!(["bar", "popup", "desktop"].contains(surface), "{}: {surface}", entry.meta.name);
            }
        }
    }

    #[test]
    fn instances_and_params() {
        let config = Config::parse(
            r#"
            [widgets.uptime]
            widget = "command"
            command = "uptime"
            max_width = 20
            "#,
        )
        .unwrap();
        let uptime = resolve("uptime", &config).unwrap();
        assert_eq!((uptime.name.as_str(), uptime.entry.meta.name), ("uptime", "command"));
        let params: Value = serde_json::from_str(&params("uptime", &uptime.entry.meta, &config)).unwrap();
        assert_eq!(params["command"], "uptime");
        assert_eq!(params["interval"], 5, "the widget's default");
        assert!(params.get("max_width").is_none() && params.get("widget").is_none());
    }
}
