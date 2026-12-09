//! User configuration, read from `$XDG_CONFIG_HOME/rashell/config.toml`.
//!
//! Every field has a default, so the file is optional and may only contain
//! the values that differ. See `config.example.toml` for all options.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use ratatui::style::Color;
use serde::{Deserialize, Deserializer};

#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct Config {
    /// Path to a monospace font, the system monospace font when unset.
    pub font: Option<PathBuf>,
    pub font_size: f32,
    pub icons: IconSet,
    /// Icon theme for application icons, GTK's when unset.
    pub icon_theme: Option<String>,
    /// Radius of rounded screen corners in pixels, 0 for square ones.
    pub screen_corners: u32,
    pub theme: Theme,
    pub bar: BarConfig,
    /// More bars (`[[bars]]`), besides `[bar]`.
    pub bars: Vec<BarConfig>,
    pub notifications: NotificationConfig,
    pub launcher: LauncherConfig,
    pub wallpaper: WallpaperConfig,
    pub lock: LockConfig,
    /// Widgets by name (`[widgets.<name>]`): params and where the script is.
    pub widgets: BTreeMap<String, WidgetConfig>,
    /// Widgets on the desktop (`[[desktop]]`).
    pub desktop: Vec<DesktopConfig>,
    /// Per-output overrides, by connector name (`[output.DP-1]`).
    pub output: BTreeMap<String, OutputConfig>,
}

/// Settings of one output, overriding the global ones.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct OutputConfig {
    /// Show a bar on this output, `true` by default.
    pub bar: Option<bool>,
    /// Wallpaper of this output instead of the selected one, `"none"` for
    /// no wallpaper surface at all.
    pub wallpaper: Option<String>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            font: None,
            font_size: 16.0,
            icons: IconSet::Unicode,
            icon_theme: None,
            screen_corners: 0,
            theme: Theme::default(),
            bar: BarConfig::default(),
            bars: Vec::new(),
            notifications: NotificationConfig::default(),
            launcher: LauncherConfig::default(),
            wallpaper: WallpaperConfig::default(),
            lock: LockConfig::default(),
            widgets: BTreeMap::new(),
            desktop: Vec::new(),
            output: BTreeMap::new(),
        }
    }
}

/// Glyphs used for icons, see [`rashell_widget::icons::IconSet`].
pub use rashell_widget::icons::IconSet;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Position {
    Top,
    Bottom,
    Left,
    Right,
}

impl Position {
    pub fn vertical(self) -> bool {
        matches!(self, Position::Left | Position::Right)
    }
}

/// How the bar's widgets are set off from each other.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum BarStyle {
    /// Separated by thin lines.
    Flat,
    /// Each widget on its own raised background.
    Segmented,
    /// Each widget in a rounded capsule (needs a font with powerline glyphs).
    Pills,
    /// The whole bar in a rounded frame, three rows high.
    Frame,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct BarConfig {
    /// `top`, `bottom`, `left` or `right`.
    pub position: Position,
    /// Outputs the bar is on, every output when empty.
    pub outputs: Vec<String>,
    /// Font size of the bar, defaults to the global `font_size`.
    pub font_size: Option<f32>,
    pub bg_alpha: f32,
    /// Widgets at the start (left or top), center and end.
    pub left: Vec<String>,
    pub center: Vec<String>,
    pub right: Vec<String>,
    pub style: BarStyle,
    /// Leaves a gap to the screen edges.
    pub floating: bool,
    /// The gap of a floating bar, in pixels.
    pub margin: i32,
    /// Width of a vertical bar, in cells.
    pub size: u16,
    /// Hidden until the pointer reaches it; windows go under it.
    pub auto_hide: bool,
    /// Widgets showing only their icon until hovered.
    pub peek: Vec<String>,
    /// Popups close when the pointer stays outside of them for this long,
    /// 0 keeps them open until Esc or another click on the module.
    pub popup_autoclose_ms: u64,
}

impl Default for BarConfig {
    fn default() -> Self {
        let strings = |list: &[&str]| list.iter().map(|s| s.to_string()).collect();
        Self {
            position: Position::Top,
            outputs: Vec::new(),
            font_size: None,
            bg_alpha: 0.92,
            left: strings(&["launcher", "workspaces", "windows"]),
            center: strings(&["clock"]),
            right: strings(&["player", "clipboard", "bluetooth", "network", "volume", "notifications", "control", "power"]),
            style: BarStyle::Flat,
            floating: false,
            margin: 6,
            size: 4,
            auto_hide: false,
            peek: Vec::new(),
            popup_autoclose_ms: 1500,
        }
    }
}

impl BarConfig {
    /// Whether the bar is shown on `output`.
    pub fn on_output(&self, output: Option<&str>) -> bool {
        self.outputs.is_empty() || output.is_some_and(|o| self.outputs.iter().any(|x| x == o))
    }
}

/// `[widgets.<name>]`: a widget instance. Keys other than these are the
/// widget's params.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
pub struct WidgetConfig {
    /// Path of the script, instead of looking it up by name.
    pub script: Option<String>,
    /// Another widget this one is an instance of, e.g. `"command"`.
    pub widget: Option<String>,
    /// Caps the width of its bar slot, in cells.
    pub max_width: Option<u16>,
    #[serde(flatten)]
    pub params: toml::Table,
}

/// `[[desktop]]`: a widget shown on the desktop, below the windows.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct DesktopConfig {
    /// The widget, as in the bar's lists.
    pub widget: String,
    /// The output it is on, every output when unset.
    pub output: Option<String>,
    /// `top-left`, `top`, `top-right`, `left`, `center`, `right`,
    /// `bottom-left`, `bottom` or `bottom-right`.
    pub anchor: String,
    /// Distance from the anchored edges, in pixels: `[x, y]`.
    pub margin: [i32; 2],
    /// Size in cells: `[columns, rows]`.
    pub size: [u16; 2],
    /// `bottom` (above the wallpaper, below windows) or `background`.
    pub layer: String,
    pub font_size: Option<f32>,
    /// Opacity of the background, 0 for none.
    pub bg_alpha: f32,
}

impl Default for DesktopConfig {
    fn default() -> Self {
        Self {
            widget: String::new(),
            output: None,
            anchor: "top-right".into(),
            margin: [32, 32],
            size: [32, 10],
            layer: "bottom".into(),
            font_size: None,
            bg_alpha: 0.6,
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct NotificationConfig {
    /// Timeout used when the application does not ask for one.
    pub timeout_ms: u64,
    pub max_visible: usize,
    /// Width of the popups in pixels.
    pub width: u32,
    pub bg_alpha: f32,
    pub history_size: usize,
    /// One card per application, showing its latest notification.
    pub group: bool,
    /// Pictures sent with notifications, and application icons.
    pub images: bool,
    /// Sounds of the freedesktop sound theme.
    pub sounds: bool,
    pub sound_theme: String,
    /// Silent between two times of day, e.g. `["22:00", "07:00"]`.
    pub quiet_hours: Vec<String>,
    /// Keeps the history across restarts.
    pub persist: bool,
    /// Per-application rules, the first matching one applies.
    pub rules: Vec<NotificationRule>,
}

impl Default for NotificationConfig {
    fn default() -> Self {
        Self {
            timeout_ms: 6000,
            max_visible: 4,
            width: 420,
            bg_alpha: 0.95,
            history_size: 100,
            group: true,
            images: true,
            sounds: false,
            sound_theme: "freedesktop".into(),
            quiet_hours: Vec::new(),
            persist: true,
            rules: Vec::new(),
        }
    }
}

/// `[[notifications.rules]]`: how notifications of an application are treated.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct NotificationRule {
    /// The application's name; `*` matches any text, e.g. `"Slack*"`.
    pub app: String,
    /// Only when the summary contains this (ignoring case).
    pub summary: Option<String>,
    /// Kept in the history without showing or sounding.
    pub mute: bool,
    /// 0 low, 1 normal, 2 critical.
    pub urgency: Option<u8>,
    pub timeout_ms: Option<u64>,
    /// Sound or no sound, whatever `sounds` says.
    pub sound: Option<bool>,
}

impl NotificationRule {
    /// Whether the rule applies to a notification.
    pub fn matches(&self, app: &str, summary: &str) -> bool {
        glob(&self.app.to_lowercase(), &app.to_lowercase()) && self.summary.as_ref().is_none_or(|s| summary.to_lowercase().contains(&s.to_lowercase()))
    }
}

/// Matches `text` against `pattern`, where `*` matches any text.
pub fn glob(pattern: &str, text: &str) -> bool {
    let parts: Vec<&str> = pattern.split('*').collect();
    if parts.len() == 1 {
        return pattern == text;
    }
    let (first, last) = (parts[0], parts[parts.len() - 1]);
    if !text.starts_with(first) || text.len() < first.len() + last.len() || !text.ends_with(last) {
        return false;
    }
    let mut rest = &text[first.len()..text.len() - last.len()];
    for part in &parts[1..parts.len() - 1] {
        match rest.find(part) {
            Some(i) => rest = &rest[i + part.len()..],
            None => return false,
        }
    }
    true
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct LauncherConfig {
    pub width: u32,
    pub height: u32,
    pub bg_alpha: f32,
    pub layout: LauncherLayout,
    /// Application icons from the icon theme, instead of letters.
    pub icons: bool,
    /// Widgets providing results, in order (see `rashell widget list`).
    pub providers: Vec<String>,
}

impl Default for LauncherConfig {
    fn default() -> Self {
        Self {
            width: 640,
            height: 420,
            bg_alpha: 0.95,
            layout: LauncherLayout::List,
            icons: true,
            providers: ["apps", "calc", "power", "windows", "clipboard", "emoji", "files", "web", "wallpapers", "ssh", "run"].map(String::from).to_vec(),
        }
    }
}

/// How the launcher shows results.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LauncherLayout {
    /// One per row, with details.
    #[default]
    List,
    /// Tiles with large icons.
    Grid,
    /// A small search box, results as you type.
    Spotlight,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct WallpaperConfig {
    /// Wallpaper shown when none was picked with `rashell wallpaper set`.
    pub name: String,
    pub fps: u32,
    /// Font size of the wallpaper, defaults to the global `font_size`.
    pub font_size: Option<f32>,
}

impl Default for WallpaperConfig {
    fn default() -> Self {
        Self { name: "matrix".into(), fps: 15, font_size: None }
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct LockConfig {
    /// Font size of the lock screen, defaults to the global `font_size`.
    pub font_size: Option<f32>,
}

impl Default for LockConfig {
    fn default() -> Self {
        Self { font_size: Some(20.0) }
    }
}

/// Colors of every component. Values are `#rrggbb` hex strings in the file.
#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(default)]
pub struct Theme {
    #[serde(deserialize_with = "hex")] pub bg: Color,
    #[serde(deserialize_with = "hex")] pub surface: Color,
    #[serde(deserialize_with = "hex")] pub fg: Color,
    #[serde(deserialize_with = "hex")] pub dim: Color,
    #[serde(deserialize_with = "hex")] pub border: Color,
    #[serde(deserialize_with = "hex")] pub accent: Color,
    #[serde(deserialize_with = "hex")] pub red: Color,
    #[serde(deserialize_with = "hex")] pub green: Color,
    #[serde(deserialize_with = "hex")] pub yellow: Color,
    #[serde(deserialize_with = "hex")] pub blue: Color,
    #[serde(deserialize_with = "hex")] pub magenta: Color,
    #[serde(deserialize_with = "hex")] pub cyan: Color,
}

impl Default for Theme {
    /// Gruvbox dark.
    fn default() -> Self {
        Self {
            bg: Color::Rgb(0x1d, 0x20, 0x21),
            surface: Color::Rgb(0x32, 0x30, 0x2f),
            fg: Color::Rgb(0xeb, 0xdb, 0xb2),
            dim: Color::Rgb(0x92, 0x83, 0x74),
            border: Color::Rgb(0x50, 0x49, 0x45),
            accent: Color::Rgb(0xfe, 0x80, 0x19),
            red: Color::Rgb(0xfb, 0x49, 0x34),
            green: Color::Rgb(0xb8, 0xbb, 0x26),
            yellow: Color::Rgb(0xfa, 0xbd, 0x2f),
            blue: Color::Rgb(0x83, 0xa5, 0x98),
            magenta: Color::Rgb(0xd3, 0x86, 0x9b),
            cyan: Color::Rgb(0x8e, 0xc0, 0x7c),
        }
    }
}

pub fn parse_hex(value: &str) -> Option<Color> {
    let hex = value.strip_prefix('#').unwrap_or(value);
    if hex.len() != 6 {
        return None;
    }
    let channel = |i: usize| u8::from_str_radix(&hex[i..i + 2], 16).ok();
    Some(Color::Rgb(channel(0)?, channel(2)?, channel(4)?))
}

fn hex<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Color, D::Error> {
    let value = String::deserialize(deserializer)?;
    parse_hex(&value).ok_or_else(|| serde::de::Error::custom(format!("invalid color `{value}`, expected #rrggbb")))
}

impl Config {
    /// The configuration file in use: the first one found in the user
    /// config directory, then in `$XDG_CONFIG_DIRS` (`/etc/xdg`), where the
    /// NixOS module puts it.
    pub fn locate() -> Option<PathBuf> {
        let system = std::env::var("XDG_CONFIG_DIRS").unwrap_or_else(|_| "/etc/xdg".into());
        std::iter::once(config_dir())
            .chain(system.split(':').filter(|d| !d.is_empty()).map(|d| PathBuf::from(d).join("rashell")))
            .map(|dir| dir.join("config.toml"))
            .find(|path| path.is_file())
    }

    /// Reads and parses a configuration file.
    pub fn from_path(path: &Path) -> Result<Self, String> {
        let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
        Self::parse(&text).map_err(|e| format!("{}: {e}", path.display()))
    }

    pub fn parse(text: &str) -> Result<Self, String> {
        toml::from_str(text).map_err(|e| e.to_string())
    }

    /// Loads the configuration, see [`locate`](Self::locate). A missing
    /// file gives the defaults, an invalid one is reported and the defaults
    /// are used instead.
    pub fn load() -> Self {
        match Self::locate() {
            Some(path) => Self::from_path(&path).unwrap_or_else(|e| {
                crate::log::error!("invalid configuration, using the defaults: {e}");
                Self::default()
            }),
            None => Self::default(),
        }
    }

    /// Overrides for the output named `name`.
    pub fn output(&self, name: Option<&str>) -> OutputConfig {
        name.and_then(|n| self.output.get(n)).cloned().unwrap_or_default()
    }

    /// The bars on `output` by index: 0 is `[bar]`, then the `[[bars]]`.
    pub fn bars_on(&self, output: Option<&str>) -> Vec<usize> {
        let enabled = self.output(output).bar != Some(false);
        std::iter::once(&self.bar)
            .chain(&self.bars)
            .enumerate()
            .filter(|(i, b)| b.on_output(output) && (*i > 0 || enabled))
            .map(|(i, _)| i)
            .collect()
    }

    /// The bar with an index of [`bars_on`](Self::bars_on).
    pub fn bar_at(&self, index: usize) -> Option<&BarConfig> {
        if index == 0 { Some(&self.bar) } else { self.bars.get(index - 1) }
    }
}

fn xdg_dir(var: &str, fallback: &str) -> PathBuf {
    std::env::var_os(var)
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .unwrap_or_else(|| home().join(fallback))
}

pub fn home() -> PathBuf {
    std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("/"))
}

pub fn config_dir() -> PathBuf {
    xdg_dir("XDG_CONFIG_HOME", ".config").join("rashell")
}

/// Directory for persistent state (clipboard history, launcher usage, ...).
pub fn state_dir() -> PathBuf {
    let dir = xdg_dir("XDG_STATE_HOME", ".local/state").join("rashell");
    let _ = std::fs::create_dir_all(&dir);
    dir
}

pub fn runtime_dir() -> PathBuf {
    std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from).unwrap_or_else(std::env::temp_dir)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn example_config_parses() {
        let text = include_str!("../config.example.toml");
        let config = Config::parse(text).unwrap();
        assert_eq!(config.font_size, 16.0);
    }

    #[test]
    fn output_overrides() {
        let config = Config::parse("[output.DP-1]\nbar = false\nwallpaper = \"fire\"\n").unwrap();
        assert_eq!(config.output(Some("DP-1")).bar, Some(false));
        assert_eq!(config.output(Some("DP-1")).wallpaper.as_deref(), Some("fire"));
        assert_eq!(config.output(Some("HDMI-A-1")).bar, None);
        assert_eq!(config.output(None).bar, None);
        assert!(Config::parse("[output.DP-1]\nbars = false\n").is_err());
    }

    #[test]
    fn bad_colors_are_rejected() {
        assert!(Config::parse("[theme]\nbg = \"red\"\n").is_err());
        assert_eq!(parse_hex("#ff8000"), Some(Color::Rgb(255, 128, 0)));
    }
}
