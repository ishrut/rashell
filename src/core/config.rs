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
    /// `[theme]`: what decides the colors.
    #[serde(rename = "theme")]
    pub theme_settings: ThemeSettings,
    /// The colors in use, resolved from `theme_settings` (and the time of
    /// day in auto mode).
    #[serde(skip)]
    pub theme: Theme,
    pub bar: BarConfig,
    /// More bars (`[[bars]]`), besides `[bar]`.
    pub bars: Vec<BarConfig>,
    pub notifications: NotificationConfig,
    pub osd: OsdConfig,
    pub idle: IdleConfig,
    pub display: DisplayConfig,
    pub location: LocationConfig,
    pub calendar: CalendarConfig,
    pub polkit: PolkitConfig,
    pub battery: BatteryConfig,
    pub launcher: LauncherConfig,
    pub wallpaper: WallpaperConfig,
    pub lock: LockConfig,
    pub dock: DockConfig,
    /// Widgets by name (`[widgets.<name>]`): params, or an instance of another widget.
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
            theme_settings: ThemeSettings::default(),
            theme: Theme::default(),
            bar: BarConfig::default(),
            bars: Vec::new(),
            notifications: NotificationConfig::default(),
            osd: OsdConfig::default(),
            idle: IdleConfig::default(),
            display: DisplayConfig::default(),
            location: LocationConfig::default(),
            calendar: CalendarConfig::default(),
            polkit: PolkitConfig::default(),
            battery: BatteryConfig::default(),
            launcher: LauncherConfig::default(),
            wallpaper: WallpaperConfig::default(),
            lock: LockConfig::default(),
            dock: DockConfig::default(),
            widgets: BTreeMap::new(),
            desktop: Vec::new(),
            output: BTreeMap::new(),
        }
    }
}

/// Glyphs used for icons, see [`crate::widgets::kit::icons::IconSet`].
pub use crate::widgets::kit::icons::IconSet;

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
    /// The whole bar in a rounded frame, three rows high: `border = ["all"]`.
    Frame,
}

/// A side of the bar with a border line, see `BarConfig::border`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Side {
    Top,
    Bottom,
    Left,
    Right,
    All,
}

/// Which sides of the bar have a border line, one cell each.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Edges {
    pub top: bool,
    pub bottom: bool,
    pub left: bool,
    pub right: bool,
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
    /// Sides with a border line: `top`, `bottom`, `left`, `right` or `all`.
    pub border: Vec<Side>,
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
            border: Vec::new(),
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
    /// The sides with a border: `border`, or every side in the frame style.
    pub fn edges(&self) -> Edges {
        let has = |side: Side| self.style == BarStyle::Frame || self.border.iter().any(|s| *s == side || *s == Side::All);
        Edges { top: has(Side::Top), bottom: has(Side::Bottom), left: has(Side::Left), right: has(Side::Right) }
    }

    /// Whether the bar is shown on `output`.
    pub fn on_output(&self, output: Option<&str>) -> bool {
        self.outputs.is_empty() || output.is_some_and(|o| self.outputs.iter().any(|x| x == o))
    }
}

/// `[widgets.<name>]`: a widget instance. Keys other than these are the
/// widget's params.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
pub struct WidgetConfig {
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

/// `[polkit]`: the authentication agent, used when no other agent holds
/// the session.
#[derive(Debug, Clone, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct PolkitConfig {
    pub enabled: bool,
}

impl Default for PolkitConfig {
    fn default() -> Self {
        Self { enabled: true }
    }
}

/// `[calendar]`: where events come from (read-only).
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct CalendarConfig {
    /// `.ics` files, or directories of them (vdirsyncer's).
    pub calendars: Vec<String>,
    /// Also read `khal list`.
    pub khal: bool,
}

/// `[location]`: where you are, for the weather and the sun. A city is
/// looked up once; coordinates win when both are set.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct LocationConfig {
    pub city: String,
    pub latitude: f64,
    pub longitude: f64,
}

/// `[display]`: output profiles.
#[derive(Debug, Clone, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct DisplayConfig {
    /// Apply the profile matching the connected outputs when they change.
    pub auto: bool,
    /// Seconds to confirm a profile applied by hand before it is reverted.
    pub revert_seconds: u32,
    pub profiles: Vec<DisplayProfile>,
}

impl Default for DisplayConfig {
    fn default() -> Self {
        Self { auto: true, revert_seconds: 15, profiles: Vec::new() }
    }
}

/// `[[display.profiles]]`: settings for a set of outputs, used when exactly
/// these outputs are connected.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct DisplayProfile {
    pub name: String,
    /// By connector name: `[display.profiles.outputs.DP-1]`.
    pub outputs: BTreeMap<String, OutputSettings>,
}

/// How an output is set up; what is left out stays as it is.
#[derive(Debug, Clone, Default, PartialEq, Deserialize, serde::Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct OutputSettings {
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub off: bool,
    /// `WIDTHxHEIGHT`, `WIDTHxHEIGHT@HZ` or `auto`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mode: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scale: Option<f64>,
    /// `[x, y]` in logical pixels.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub position: Option<[i32; 2]>,
    /// `normal`, `90`, `180`, `270`, `flipped`, `flipped-90`, …
    #[serde(skip_serializing_if = "Option::is_none")]
    pub transform: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub vrr: Option<bool>,
}

/// `[idle]`: what happens when the computer is left alone. Off unless
/// `enabled`, so it never fights another idle daemon.
#[derive(Debug, Clone, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct IdleConfig {
    pub enabled: bool,
    /// Seconds of inactivity before each stage, 0 for never.
    pub dim: u32,
    pub lock: u32,
    pub screen_off: u32,
    pub suspend: u32,
    /// How dark dimming makes the screens, 0 to 1.
    pub dim_level: f32,
    /// Other timeouts on battery.
    pub battery: IdleTimeouts,
    /// Lock before suspending and on `loginctl lock-session`.
    pub lock_before_sleep: bool,
    /// Stay awake while media plays, or while a window is fullscreen.
    pub inhibit_media: bool,
    pub inhibit_fullscreen: bool,
}

impl Default for IdleConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            dim: 240,
            lock: 300,
            screen_off: 330,
            suspend: 0,
            dim_level: 0.5,
            battery: IdleTimeouts { dim: Some(120), lock: Some(180), screen_off: Some(200), suspend: Some(600) },
            lock_before_sleep: true,
            inhibit_media: true,
            inhibit_fullscreen: true,
        }
    }
}

/// `[idle.battery]`: timeouts replacing `[idle]`'s on battery.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct IdleTimeouts {
    pub dim: Option<u32>,
    pub lock: Option<u32>,
    pub screen_off: Option<u32>,
    pub suspend: Option<u32>,
}

/// `[battery]`: alerts while discharging.
#[derive(Debug, Clone, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct BatteryConfig {
    pub alerts: bool,
    /// Percentages of the notifications.
    pub warn: u8,
    pub critical: u8,
    /// `suspend`, `hibernate`, `poweroff` or `none` at `action_at` percent.
    pub action: String,
    pub action_at: u8,
}

impl Default for BatteryConfig {
    fn default() -> Self {
        // UPower's own critical action usually takes care of the end
        Self { alerts: true, warn: 15, critical: 5, action: "none".into(), action_at: 3 }
    }
}

/// `[osd]`: on-screen displays of volume, brightness and such.
#[derive(Debug, Clone, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct OsdConfig {
    pub enabled: bool,
    pub position: OsdPosition,
    /// How long one stays, in milliseconds.
    pub timeout_ms: u64,
    pub bg_alpha: f32,
    /// What shows: volume, mic, brightness, caps_lock, layout, profile.
    pub show: Vec<String>,
}

impl Default for OsdConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            position: OsdPosition::Right,
            timeout_ms: 1500,
            bg_alpha: 0.92,
            show: ["volume", "mic", "brightness", "caps_lock", "layout", "profile"].map(String::from).to_vec(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum OsdPosition {
    #[default]
    Right,
    Left,
    Top,
    Bottom,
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
    /// Settings of scenes: `[wallpaper.params.<scene>]`.
    pub params: toml::Table,
    /// `dissolve`, `wipe`, `melt`, `scramble`, `crt`, `random` or `none`.
    pub transition: String,
    pub transition_ms: u64,
    /// Wallpapers to rotate through: names, pictures, folders of pictures.
    pub slideshow: Vec<String>,
    /// Seconds between slideshow changes.
    pub interval: u64,
    pub shuffle: bool,
    /// Wallpapers for the theme's dark and light modes, set when it switches.
    pub dark: String,
    pub light: String,
}

impl Default for WallpaperConfig {
    fn default() -> Self {
        Self {
            name: "matrix".into(),
            fps: 15,
            font_size: None,
            params: toml::Table::new(),
            transition: "random".into(),
            transition_ms: 1200,
            slideshow: Vec::new(),
            interval: 600,
            shuffle: false,
            dark: String::new(),
            light: String::new(),
        }
    }
}

/// `[dock]`: the windows of the workspace, revealed at the bottom edge.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct DockConfig {
    pub enabled: bool,
    /// Height of the strip along the bottom edge that reveals it, in pixels.
    pub trigger: u32,
    /// It collapses this long after the pointer left it.
    pub autoclose_ms: u64,
    /// Gap between it and the bottom edge, in pixels.
    pub margin: i32,
    pub bg_alpha: f32,
}

impl Default for DockConfig {
    fn default() -> Self {
        Self { enabled: false, trigger: 2, autoclose_ms: 400, margin: 6, bg_alpha: 0.9 }
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct LockConfig {
    /// Font size of the lock screen, defaults to the global `font_size`.
    pub font_size: Option<f32>,
    /// The scene behind the lock: `stars` (the lock's own), a scene's name,
    /// or `wallpaper` (the desktop's, when it is a built-in scene or a picture).
    pub scene: String,
    /// `center`, `corner`, `split` or `minimal`.
    pub layout: String,
    /// What the information line shows: battery, media, notifications, layout.
    pub show: Vec<String>,
    /// Seconds after an idle lock in which any key unlocks, 0 for none.
    pub grace_seconds: u64,
    /// Turns the screens off after this many seconds without input on the
    /// lock, 0 for never.
    pub screens_off_after: u64,
}

impl Default for LockConfig {
    fn default() -> Self {
        Self {
            font_size: Some(20.0),
            scene: "stars".into(),
            layout: "center".into(),
            show: ["battery", "media", "notifications", "layout"].map(String::from).to_vec(),
            grace_seconds: 0,
            screens_off_after: 0,
        }
    }
}

/// `[theme]`: a palette (or one for dark and one for light mode), when to
/// be dark, and colors replacing the palette's. Resolved into a [`Theme`]
/// by `crate::theme`.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ThemeSettings {
    /// A built-in palette (`rashell theme list`), its family
    /// (`catppuccin`), or `wallpaper` for colors taken from the wallpaper.
    pub palette: Option<String>,
    /// `dark`, `light` or `auto`; the palette's own when unset.
    pub mode: Option<ThemeMode>,
    /// Palettes for each mode, instead of `palette`'s family.
    pub dark: Option<String>,
    pub light: Option<String>,
    /// What `auto` follows.
    pub schedule: Schedule,
    /// Light from `day` to `night` with the `time` schedule.
    pub day: Option<String>,
    pub night: Option<String>,
    /// Where you are, for the `sun` schedule.
    pub latitude: f64,
    pub longitude: f64,
    /// Sets GNOME's `color-scheme` to follow, so apps go dark too.
    pub gnome: Option<bool>,
    /// Border style of popups, the launcher, notifications and the lock.
    pub borders: BorderStyle,
    /// Files written from templates when the colors change.
    pub templates: Vec<TemplateConfig>,
    #[serde(deserialize_with = "opt_hex")] pub bg: Option<Color>,
    #[serde(deserialize_with = "opt_hex")] pub surface: Option<Color>,
    #[serde(deserialize_with = "opt_hex")] pub fg: Option<Color>,
    #[serde(deserialize_with = "opt_hex")] pub dim: Option<Color>,
    #[serde(deserialize_with = "opt_hex")] pub border: Option<Color>,
    #[serde(deserialize_with = "opt_hex")] pub accent: Option<Color>,
    #[serde(deserialize_with = "opt_hex")] pub red: Option<Color>,
    #[serde(deserialize_with = "opt_hex")] pub green: Option<Color>,
    #[serde(deserialize_with = "opt_hex")] pub yellow: Option<Color>,
    #[serde(deserialize_with = "opt_hex")] pub blue: Option<Color>,
    #[serde(deserialize_with = "opt_hex")] pub magenta: Option<Color>,
    #[serde(deserialize_with = "opt_hex")] pub cyan: Option<Color>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ThemeMode {
    Dark,
    Light,
    /// By `schedule`.
    Auto,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Schedule {
    /// Light between `day` and `night`.
    #[default]
    Time,
    /// Light while the sun is up at `latitude`, `longitude`.
    Sun,
}

/// `[[theme.templates]]`: a file written from a template with the colors.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct TemplateConfig {
    /// A bundled template (`rashell theme templates`) or a template file.
    pub template: String,
    /// Where to write it; the bundled template's usual place when unset.
    pub output: Option<String>,
    /// A shell command run after writing it, e.g. to reload the app.
    pub reload: Option<String>,
}

/// How boxes are drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum BorderStyle {
    #[default]
    Rounded,
    Plain,
    Double,
    Thick,
    /// `+`, `-` and `|`, for any font.
    Ascii,
}

impl BorderStyle {
    pub fn set(self) -> ratatui::symbols::border::Set<'static> {
        use ratatui::symbols::border;
        match self {
            BorderStyle::Rounded => border::ROUNDED,
            BorderStyle::Plain => border::PLAIN,
            BorderStyle::Double => border::DOUBLE,
            BorderStyle::Thick => border::THICK,
            BorderStyle::Ascii => border::Set {
                top_left: "+",
                top_right: "+",
                bottom_left: "+",
                bottom_right: "+",
                vertical_left: "|",
                vertical_right: "|",
                horizontal_top: "-",
                horizontal_bottom: "-",
            },
        }
    }
}

/// Colors of every component, resolved from [`ThemeSettings`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Theme {
    pub bg: Color,
    pub surface: Color,
    pub fg: Color,
    pub dim: Color,
    pub border: Color,
    pub accent: Color,
    pub red: Color,
    pub green: Color,
    pub yellow: Color,
    pub blue: Color,
    pub magenta: Color,
    pub cyan: Color,
    /// Whether it is a dark theme.
    pub dark: bool,
    pub borders: BorderStyle,
}

impl Theme {
    /// A bordered block in the theme's border style.
    pub fn block<'a>(&self) -> ratatui::widgets::Block<'a> {
        ratatui::widgets::Block::bordered().border_set(self.borders.set())
    }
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
            dark: true,
            borders: BorderStyle::Rounded,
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

fn opt_hex<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<Color>, D::Error> {
    let value = String::deserialize(deserializer)?;
    parse_hex(&value).map(Some).ok_or_else(|| serde::de::Error::custom(format!("invalid color `{value}`, expected #rrggbb")))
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
        let mut table: toml::Table = text.parse().map_err(|e: toml::de::Error| e.to_string())?;
        // a look's settings go beneath the file's own
        if let Some(look) = table.remove("look") {
            let name = look.as_str().ok_or("`look` is a name or a file")?;
            let mut base = crate::theme::looks::load(name)?;
            crate::theme::looks::merge(&mut base, table);
            table = base;
        }
        let mut config: Self = table.try_into().map_err(|e: toml::de::Error| e.to_string())?;
        config.theme = crate::theme::resolve(&config.theme_settings);
        Ok(config)
    }

    /// Loads the configuration, see [`locate`](Self::locate). A missing
    /// file gives the defaults, an invalid one is reported and the defaults
    /// are used instead.
    pub fn load() -> Self {
        match Self::locate() {
            Some(path) => Self::from_path(&path).unwrap_or_else(|e| {
                crate::core::log::error!("invalid configuration, using the defaults: {e}");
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
        let text = include_str!("../../config.example.toml");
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
