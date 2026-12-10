#!/usr/bin/env -S rashell widget run
//! The control center: quick settings, sliders and tabs for audio, a
//! neofetch-style summary of the system, the theme (palette and dark or
//! light), the wallpaper, network, bluetooth, weather and power. Click the bar button (or `rashell popup control`) to open it, as
//! a popup or, with `sidebar`, a full-height side panel.
//!
//! In the panel: Tab / Shift+Tab or the number keys switch tabs, arrows and
//! Enter pick in lists, the wheel changes sliders.
//!
//! ```cargo
//! [dependencies]
//! chrono = { version = "0.4", default-features = false, features = ["clock", "std"] }
//! ```
//!
//! ```rashell
//! name = "control"
//! api = 1
//! surfaces = ["bar", "popup"]
//! [params]
//! sidebar = ""            # "left" or "right": a side panel instead of a popup
//! width = 62
//! height = 30
//! tabs = ["home", "audio", "fetch", "theme", "wallpaper", "network", "bluetooth", "weather", "power"]
//! city = ""              # weather: empty for the shell's `[location]`
//! latitude = 0.0
//! longitude = 0.0
//! units = "celsius"
//! hotspot_ssid = "rashell"
//! hotspot_password = ""   # 8 characters or more to offer the hotspot
//! ```

use std::time::{Duration, Instant};

use chrono::{Local, NaiveDate, NaiveDateTime};
use rashell_widget::api::audio::{Audio, AudioAction, Direction, Target};
use rashell_widget::api::bluetooth::{Bluetooth, BluetoothAction};
use rashell_widget::api::media::{Control as MediaControl, Media, MediaAction};
use rashell_widget::api::network::{Enterprise, HotspotConfig, Network, NetworkAction};
use rashell_widget::api::notifications::{NotificationAction, Notifications};
use rashell_widget::api::{Brightness, BrightnessAction, BluetoothScan, Calendar, Compositor, NetworkScan, Outputs, Power, PowerAction, Session, Shell, ShellAction, ThemeChoice};
use rashell_widget::prelude::*;
use rashell_widget::ui::ellipsize;
use rashell_widget::weather::{Location, Report, describe};
use rashell_widget::Side;

#[derive(Deserialize, Clone)]
#[serde(default)]
struct Params {
    sidebar: String,
    width: u16,
    height: u16,
    tabs: Vec<String>,
    city: String,
    latitude: f64,
    longitude: f64,
    units: String,
    hotspot_ssid: String,
    hotspot_password: String,
}

impl Default for Params {
    fn default() -> Self {
        Self {
            sidebar: String::new(),
            width: 62,
            height: 30,
            tabs: TABS.iter().map(|t| t.name().to_string()).collect(),
            city: String::new(),
            latitude: 0.0,
            longitude: 0.0,
            units: "celsius".into(),
            hotspot_ssid: "rashell".into(),
            hotspot_password: String::new(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Tab {
    Home,
    Audio,
    Fetch,
    Theme,
    Wallpaper,
    Network,
    Bluetooth,
    Weather,
    Power,
}

const TABS: [Tab; 9] = [Tab::Home, Tab::Audio, Tab::Fetch, Tab::Theme, Tab::Wallpaper, Tab::Network, Tab::Bluetooth, Tab::Weather, Tab::Power];

impl Tab {
    fn name(self) -> &'static str {
        match self {
            Tab::Home => "home",
            Tab::Audio => "audio",
            Tab::Fetch => "fetch",
            Tab::Theme => "theme",
            Tab::Wallpaper => "wallpaper",
            Tab::Network => "network",
            Tab::Bluetooth => "bluetooth",
            Tab::Weather => "weather",
            Tab::Power => "power",
        }
    }

    fn icon(self, theme: &Theme) -> &'static str {
        let i = theme.icons();
        match self {
            Tab::Home => i.home,
            Tab::Audio => i.volume,
            Tab::Fetch => i.cpu,
            Tab::Theme => i.picker,
            Tab::Wallpaper => i.screen,
            Tab::Network => i.wifi,
            Tab::Bluetooth => i.bluetooth,
            Tab::Weather => i.sun,
            Tab::Power => i.power,
        }
    }
}

// ---- hit ids: a kind in the high bits, an index in the low ones ----

const TAB: u64 = 1;
const TOGGLE: u64 = 2;
const SLIDER: u64 = 3;
const MEDIA: u64 = 4;
const SINK: u64 = 5;
const SOURCE: u64 = 6;
const STREAM: u64 = 7;
const AP: u64 = 8;
const VPN: u64 = 9;
const BT: u64 = 10;
const BT_PAIR: u64 = 11;
const BT_TRUST: u64 = 12;
const BT_FORGET: u64 = 13;
const PROFILE: u64 = 18;
const SESSION: u64 = 19;
const MUTE: u64 = 21;
const THEME_MODE: u64 = 22;
const PALETTE: u64 = 23;
const THEME_RESET: u64 = 24;
const WALLPAPER: u64 = 25;
/// Previous, next, the picker.
const WALLPAPER_NAV: u64 = 26;

/// The modes the theme tab offers.
const MODES: [&str; 3] = ["dark", "light", "auto"];

fn id(kind: u64, index: usize) -> u64 {
    kind << 32 | index as u64
}

fn split_id(hit: u64) -> (u64, usize) {
    (hit >> 32, (hit & 0xffff_ffff) as usize)
}

/// Quick toggles of the home tab.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Toggle {
    Wifi,
    Bluetooth,
    Dnd,
    NightLight,
    Caffeine,
    Dark,
    Profile,
}

const TOGGLES: [Toggle; 7] = [Toggle::Wifi, Toggle::Bluetooth, Toggle::Dnd, Toggle::NightLight, Toggle::Caffeine, Toggle::Dark, Toggle::Profile];

/// Sliders of the home tab.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Slider {
    Volume,
    Mic,
    Brightness,
}

const SLIDERS: [Slider; 3] = [Slider::Volume, Slider::Mic, Slider::Brightness];

/// Session buttons of the power tab.
const SESSIONS: [(&str, Session); 5] = [("lock", Session::Lock), ("suspend", Session::Suspend), ("log out", Session::Logout), ("reboot", Session::Reboot), ("shut down", Session::Poweroff)];

// ---- calendar events ----

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct CalEvent {
    start: NaiveDateTime,
    all_day: bool,
    summary: String,
}

// ---- fetch ----

/// What the fetch tab shows, neofetch style: read once when the tab
/// opens, the changing values on each tick.
#[derive(Default)]
struct Fetch {
    /// `ID` of `/etc/os-release`, for the logo.
    os_id: String,
    os: String,
    host: String,
    kernel: String,
    shell: String,
    cpu: String,
    gpu: String,
    /// Seconds.
    uptime: u64,
    /// Used and total bytes.
    memory: (u64, u64),
    swap: (u64, u64),
    read: bool,
}

/// A `KEY=value` of `/etc/os-release`, unquoted.
fn os_release(text: &str, key: &str) -> Option<String> {
    let line = text.lines().find(|l| l.split_once('=').is_some_and(|(k, _)| k == key))?;
    Some(line.split_once('=')?.1.trim_matches('"').to_string())
}

fn read_file(path: &str) -> String {
    std::fs::read_to_string(path).map(|s| s.trim().to_string()).unwrap_or_default()
}

impl Fetch {
    fn sample(&mut self) {
        if !self.read {
            self.read = true;
            let release = read_file("/etc/os-release");
            self.os_id = os_release(&release, "ID").unwrap_or_default();
            let name = os_release(&release, "PRETTY_NAME").or_else(|| os_release(&release, "NAME")).unwrap_or_else(|| "Linux".into());
            self.os = format!("{name} {}", std::env::consts::ARCH);
            // a laptop's model, or a desktop's motherboard
            let product = read_file("/sys/devices/virtual/dmi/id/product_name");
            let board = read_file("/sys/devices/virtual/dmi/id/board_name");
            let vendor = read_file("/sys/devices/virtual/dmi/id/board_vendor");
            let filler = |s: &str| s.is_empty() || s.to_lowercase().contains("to be filled") || s.to_lowercase().contains("default string");
            self.host = if filler(&product) { format!("{vendor} {board}").trim().to_string() } else { product };
            self.kernel = format!("Linux {}", read_file("/proc/sys/kernel/osrelease"));
            self.shell = std::env::var("SHELL").ok().and_then(|s| s.rsplit('/').next().map(String::from)).unwrap_or_default();
            let cpuinfo = read_file("/proc/cpuinfo");
            let model = cpuinfo.lines().find(|l| l.starts_with("model name")).and_then(|l| l.split_once(':')).map(|(_, m)| m.trim().to_string()).unwrap_or_default();
            let threads = cpuinfo.lines().filter(|l| l.starts_with("processor")).count();
            let mhz: f64 = read_file("/sys/devices/system/cpu/cpu0/cpufreq/cpuinfo_max_freq").parse::<f64>().unwrap_or(0.0) / 1000.0;
            // an APU names its graphics after `w/`
            let (cpu, integrated) = match model.split_once(" w/ ") {
                Some((cpu, gpu)) => (cpu.to_string(), Some(gpu.to_string())),
                None => (model.clone(), None),
            };
            let clock = if mhz > 0.0 { format!(" @ {:.2} GHz", mhz / 1000.0) } else { String::new() };
            self.cpu = format!("{cpu} ({threads}){clock}");
            self.gpu = gpu_name(integrated);
        }
        self.uptime = read_file("/proc/uptime").split('.').next().and_then(|s| s.parse().ok()).unwrap_or(0);
        let meminfo = read_file("/proc/meminfo");
        let field = |name: &str| meminfo.lines().find(|l| l.starts_with(name)).and_then(|l| l.split_whitespace().nth(1)?.parse::<u64>().ok()).unwrap_or(0) * 1024;
        self.memory = (field("MemTotal:").saturating_sub(field("MemAvailable:")), field("MemTotal:"));
        self.swap = (field("SwapTotal:").saturating_sub(field("SwapFree:")), field("SwapTotal:"));
    }
}

/// The graphics card: the name an APU gives, else its driver, with its
/// video memory.
fn gpu_name(integrated: Option<String>) -> String {
    for card in 0..8 {
        let dir = format!("/sys/class/drm/card{card}/device");
        let Ok(driver) = std::fs::read_link(format!("{dir}/driver")) else { continue };
        let driver = driver.file_name().map(|d| d.to_string_lossy().into_owned()).unwrap_or_default();
        let vram = read_file(&format!("{dir}/mem_info_vram_total")).parse::<u64>().ok().filter(|v| *v > 0).map(|v| format!(", {}", bytes(v))).unwrap_or_default();
        return match &integrated {
            Some(name) => format!("{name} ({driver}{vram})"),
            None => format!("{driver}{vram}"),
        };
    }
    integrated.unwrap_or_default()
}

fn bytes(n: u64) -> String {
    let gib = n as f64 / (1024.0 * 1024.0 * 1024.0);
    if gib >= 1.0 { format!("{gib:.1}G") } else { format!("{:.0}M", n as f64 / (1024.0 * 1024.0)) }
}

/// A distribution's logo: its lines and their two colors (neofetch's small
/// logos). Tux for the others.
fn logo(os_id: &str) -> (&'static [&'static str], bool) {
    const NIXOS: [&str; 7] = ["  \\\\  \\\\ //", " ==\\\\__\\\\/ //", "   //   \\\\//", "==//     //==", " //\\\\___//", "// /\\\\  \\\\==", "  // \\\\  \\\\"];
    const TUX: [&str; 7] = ["    ___", "   (.. |", "   (<> |", "  / __  \\", " ( /  \\ /|", "_/\\ __)/_)", "\\/-____\\/"];
    if os_id == "nixos" { (&NIXOS, true) } else { (&TUX, false) }
}

fn duration(secs: u64) -> String {
    let (d, h, m) = (secs / 86400, secs / 3600 % 24, secs / 60 % 60);
    if d > 0 { format!("{d}d {h}h") } else if h > 0 { format!("{h}h {m:02}m") } else { format!("{m}m") }
}

// ---- the widget ----

/// A text field for a wifi password, or enterprise credentials.
struct Prompt {
    ssid: String,
    enterprise: bool,
    identity: String,
    password: String,
    /// 0 for the identity, 1 for the password.
    field: usize,
}

enum Message {
    Weather(Result<Report, String>),
}

struct ControlCenter {
    params: Params,
    tab: usize,
    /// Selection in the tab's list.
    selected: usize,
    /// Where each slider's bar is, for clicks.
    bars: Vec<(u64, Rect)>,
    weather: Option<Result<Report, String>>,
    weather_at: Option<Instant>,
    /// Events of the `Calendar` topic, in local time.
    events: Vec<CalEvent>,
    fetch: Fetch,
    prompt: Option<Prompt>,
    /// A session button waiting for a second click.
    armed: Option<usize>,
    scanning: (bool, bool),
}

impl ControlCenter {
    fn tabs(&self) -> Vec<Tab> {
        // `system` is the fetch tab's old name
        let tabs: Vec<Tab> = self.params.tabs.iter().filter_map(|n| TABS.iter().copied().find(|t| t.name() == n || (n == "system" && *t == Tab::Fetch))).collect();
        if tabs.is_empty() { vec![Tab::Home] } else { tabs }
    }

    fn current(&self) -> Tab {
        let tabs = self.tabs();
        tabs[self.tab.min(tabs.len() - 1)]
    }

    fn open(&self, ctx: &Ctx<Self>) -> bool {
        ctx.popups().next().is_some()
    }

    fn spec(&self) -> PopupSpec {
        let mut spec = PopupSpec::new("control center", (self.params.width.max(30), self.params.height.max(10)));
        spec.esc_closes = false;
        spec.autoclose = self.params.sidebar.is_empty() && self.prompt.is_none();
        match self.params.sidebar.as_str() {
            "left" => spec.sidebar(Side::Left),
            "right" => spec.sidebar(Side::Right),
            _ => spec,
        }
    }

    /// Fetches the weather and the events when they are old.
    fn refresh(&mut self, ctx: &mut Ctx<Self>) {
        let stale = |t: Option<Instant>, secs| t.is_none_or(|t: Instant| t.elapsed() > Duration::from_secs(secs));
        if stale(self.weather_at, 900) {
            self.weather_at = Some(Instant::now());
            let fahrenheit = self.params.units == "fahrenheit";
            let own = (self.params.latitude != 0.0 || self.params.longitude != 0.0).then_some((self.params.latitude, self.params.longitude));
            let shared = ctx.state::<Shell>().and_then(|s| s.location.clone());
            let location = match (own, self.params.city.trim().is_empty(), shared) {
                (Some(coordinates), _, _) => Location { city: self.params.city.clone(), coordinates: Some(coordinates), fahrenheit },
                (None, false, _) => Location { city: self.params.city.clone(), coordinates: None, fahrenheit },
                (None, true, Some(p)) => Location { city: p.name, coordinates: Some((p.latitude, p.longitude)), fahrenheit },
                (None, true, None) => {
                    self.weather = Some(Err("set `[location]` (or the widget's `city`)".into()));
                    self.weather_at = None;
                    return;
                }
            };
            let sender = ctx.sender();
            std::thread::spawn(move || sender.send(Message::Weather(rashell_widget::weather::fetch(&location))));
        }
    }

    /// Scans for networks and devices only while their tab shows.
    fn follow_scans(&mut self, ctx: &mut Ctx<Self>) {
        let open = self.open(ctx);
        let (net, bt) = (open && self.current() == Tab::Network, open && self.current() == Tab::Bluetooth);
        if net != self.scanning.0 {
            if net { ctx.subscribe::<NetworkScan>() } else { ctx.unsubscribe::<NetworkScan>() }
        }
        if bt != self.scanning.1 {
            if bt { ctx.subscribe::<BluetoothScan>() } else { ctx.unsubscribe::<BluetoothScan>() }
        }
        self.scanning = (net, bt);
    }

    fn switch(&mut self, ctx: &mut Ctx<Self>, tab: usize) {
        self.tab = tab.min(self.tabs().len() - 1);
        self.selected = 0;
        self.armed = None;
        self.follow_scans(ctx);
    }

    fn toggle_on(&self, ctx: &Ctx<Self>, toggle: Toggle) -> (bool, String) {
        let shell = ctx.state::<Shell>();
        match toggle {
            Toggle::Wifi => (ctx.state::<Network>().is_some_and(|n| n.wifi_enabled), "Wi-Fi".into()),
            Toggle::Bluetooth => (ctx.state::<Bluetooth>().is_some_and(|b| b.powered), "Bluetooth".into()),
            Toggle::Dnd => (ctx.state::<Notifications>().is_some_and(|n| n.dnd), "Silent".into()),
            Toggle::NightLight => (shell.is_some_and(|s| s.night_light.is_some()), "Night".into()),
            Toggle::Caffeine => (shell.is_some_and(|s| s.caffeine), "Awake".into()),
            Toggle::Dark => (shell.is_some_and(|s| s.dark), "Dark".into()),
            Toggle::Profile => {
                let profile = ctx.state::<Power>().and_then(|p| p.profile.clone()).unwrap_or_else(|| "profile".into());
                (profile != "balanced" && profile != "profile", profile.replace('-', " "))
            }
        }
    }

    fn flip(&self, ctx: &mut Ctx<Self>, toggle: Toggle) {
        let (on, _) = self.toggle_on(ctx, toggle);
        match toggle {
            Toggle::Wifi => ctx.act_or_log(NetworkAction::SetWifi(!on)),
            Toggle::Bluetooth => ctx.act_or_log(BluetoothAction::SetPowered(!on)),
            Toggle::Dnd => ctx.act_or_log(NotificationAction::SetDnd(!on)),
            Toggle::NightLight => ctx.act_or_log(ShellAction::NightLight((!on).then_some(4000))),
            Toggle::Caffeine => ctx.act_or_log(ShellAction::Caffeine(!on)),
            Toggle::Dark => ctx.act_or_log(ShellAction::ColorScheme { dark: !on }),
            Toggle::Profile => {
                // the next profile
                let Some(power) = ctx.state::<Power>().cloned() else { return };
                let at = power.profiles.iter().position(|p| Some(p) == power.profile.as_ref()).map_or(0, |i| i + 1);
                if let Some(next) = power.profiles.get(at % power.profiles.len().max(1)) {
                    ctx.act_or_log(PowerAction::SetProfile(next.clone()));
                }
            }
        }
    }

    /// A slider's value (0 to 1) and label, `None` when it has nothing to control.
    fn slider(&self, ctx: &Ctx<Self>, slider: Slider) -> Option<(f32, bool, &'static str)> {
        let icons = ctx.theme().icons();
        match slider {
            Slider::Volume => ctx.state::<Audio>()?.default_sink().map(|d| (d.volume, d.muted, if d.muted { icons.muted } else { icons.volume })),
            Slider::Mic => ctx.state::<Audio>()?.default_source().map(|d| (d.volume, d.muted, icons.mic)),
            Slider::Brightness => ctx.state::<Brightness>()?.displays.first().map(|d| (f32::from(d.percent) / 100.0, false, icons.brightness)),
        }
    }

    fn set_slider(&self, ctx: &mut Ctx<Self>, slider: Slider, value: f32) {
        let value = value.clamp(0.0, 1.0);
        match slider {
            Slider::Volume => ctx.act_or_log(AudioAction::SetVolume(Target::DefaultSink, value)),
            Slider::Mic => ctx.act_or_log(AudioAction::SetVolume(Target::DefaultSource, value)),
            Slider::Brightness => ctx.act_or_log(BrightnessAction::Set(None, (value * 100.0).round() as u8)),
        }
    }

    fn nudge(&self, ctx: &mut Ctx<Self>, slider: Slider, steps: i32) {
        match slider {
            Slider::Volume => ctx.act_or_log(AudioAction::ChangeVolume(Target::DefaultSink, steps as f32 * 0.05)),
            Slider::Mic => ctx.act_or_log(AudioAction::ChangeVolume(Target::DefaultSource, steps as f32 * 0.05)),
            Slider::Brightness => ctx.act_or_log(BrightnessAction::Change(None, (steps * 5).clamp(-100, 100) as i8)),
        }
    }

    /// The events of the `Calendar` topic, in local time.
    fn take_events(&mut self, ctx: &Ctx<Self>) {
        let Some(calendar) = ctx.state::<Calendar>() else { return };
        self.events = calendar
            .events
            .iter()
            .filter_map(|e| Some(CalEvent { start: chrono::DateTime::from_timestamp(e.start, 0)?.with_timezone(&Local).naive_local(), all_day: e.all_day, summary: e.summary.clone() }))
            .collect();
    }

    /// The upcoming events, from today.
    fn upcoming(&self) -> impl Iterator<Item = &CalEvent> {
        let today = Local::now().date_naive();
        self.events.iter().filter(move |e| e.start.date() >= today)
    }

    /// Length of the list of the current tab, for keyboard selection.
    fn list_len(&self, ctx: &Ctx<Self>) -> usize {
        match self.current() {
            Tab::Network => ctx.state::<Network>().map_or(0, |n| n.access_points.len()),
            Tab::Bluetooth => ctx.state::<Bluetooth>().map_or(0, |b| b.devices.len()),
            Tab::Audio => ctx.state::<Audio>().map_or(0, |a| a.sinks.len() + a.sources.len()),
            Tab::Theme => ctx.state::<Shell>().map_or(0, |s| s.palettes.len()),
            Tab::Wallpaper => ctx.state::<Shell>().map_or(0, |s| s.wallpapers.len()),
            _ => 0,
        }
    }

    /// Enter on the selection of a list.
    fn choose(&mut self, ctx: &mut Ctx<Self>) {
        let kind = match self.current() {
            Tab::Network => AP,
            Tab::Bluetooth => BT,
            Tab::Theme => PALETTE,
            Tab::Wallpaper => WALLPAPER,
            Tab::Audio => {
                let sinks = ctx.state::<Audio>().map_or(0, |a| a.sinks.len());
                if self.selected < sinks { SINK } else { SOURCE }
            }
            _ => return,
        };
        let index = if kind == SOURCE { self.selected - ctx.state::<Audio>().map_or(0, |a| a.sinks.len()) } else { self.selected };
        self.click(ctx, id(kind, index), Button::Left, Position::default());
    }

    fn click(&mut self, ctx: &mut Ctx<Self>, hit: u64, button: Button, pos: Position) {
        let (kind, index) = split_id(hit);
        match kind {
            TAB => self.switch(ctx, index),
            TOGGLE => {
                if let Some(&t) = TOGGLES.get(index) {
                    self.flip(ctx, t);
                }
            }
            SLIDER => {
                let Some(&slider) = SLIDERS.get(index) else { return };
                if let Some((_, rect)) = self.bars.iter().find(|(h, _)| *h == hit) {
                    self.set_slider(ctx, slider, slider_value(*rect, pos.x));
                }
            }
            MUTE => match index {
                0 => ctx.act_or_log(AudioAction::ToggleMute(Target::DefaultSink)),
                _ => ctx.act_or_log(AudioAction::ToggleMute(Target::DefaultSource)),
            },
            MEDIA => {
                let control = [MediaControl::Previous, MediaControl::PlayPause, MediaControl::Next][index.min(2)];
                ctx.act_or_log(MediaAction::Control(None, control));
            }
            SINK | SOURCE => {
                let Some(audio) = ctx.state::<Audio>() else { return };
                let list = if kind == SINK { &audio.sinks } else { &audio.sources };
                if let Some(device) = list.get(index) {
                    let action = if button == Button::Right { AudioAction::ToggleMute(Target::Node(device.id)) } else { AudioAction::SetDefault(device.id) };
                    ctx.act_or_log(action);
                }
            }
            STREAM => {
                if let Some(stream) = ctx.state::<Audio>().and_then(|a| a.streams.get(index)) {
                    ctx.act_or_log(AudioAction::ToggleMute(Target::Node(stream.id)));
                }
            }
            AP => {
                let Some(net) = ctx.state::<Network>() else { return };
                let Some(ap) = net.access_points.get(index).cloned() else { return };
                if ap.in_use {
                    if let Some(device) = net.devices.iter().find(|d| d.kind == "wifi") {
                        ctx.act_or_log(NetworkAction::Disconnect(device.name.clone()));
                    }
                } else if ap.secure && !ap.saved {
                    self.prompt = Some(Prompt { ssid: ap.ssid, enterprise: ap.enterprise, identity: String::new(), password: String::new(), field: usize::from(!ap.enterprise) });
                } else {
                    ctx.act_or_log(NetworkAction::Connect { ssid: ap.ssid, password: None });
                }
            }
            VPN => {
                let Some(net) = ctx.state::<Network>() else { return };
                if index == net.vpns.len() {
                    // the hotspot row
                    let on = net.hotspot;
                    let config = (!on).then(|| HotspotConfig { ssid: self.params.hotspot_ssid.clone(), password: self.params.hotspot_password.clone() });
                    ctx.act_or_log(NetworkAction::Hotspot(config));
                } else if let Some(vpn) = net.vpns.get(index) {
                    ctx.act_or_log(NetworkAction::SetConnection { name: vpn.name.clone(), active: !vpn.active });
                }
            }
            BT | BT_PAIR | BT_TRUST | BT_FORGET => {
                let Some(device) = ctx.state::<Bluetooth>().and_then(|b| b.devices.get(index)).cloned() else { return };
                let action = match kind {
                    BT_PAIR => BluetoothAction::Pair(device.path),
                    BT_TRUST => BluetoothAction::SetTrusted(device.path, !device.trusted),
                    BT_FORGET => BluetoothAction::Remove(device.path),
                    _ if device.connected => BluetoothAction::Disconnect(device.path),
                    _ => BluetoothAction::Connect(device.path),
                };
                ctx.act_or_log(action);
            }
            THEME_MODE => {
                if let Some(mode) = MODES.get(index) {
                    ctx.act_or_log(ShellAction::Theme(ThemeChoice::Mode(mode.to_string())));
                }
            }
            PALETTE => {
                self.selected = index;
                if let Some(palette) = ctx.state::<Shell>().and_then(|s| s.palettes.get(index)).map(|p| p.name.clone()) {
                    ctx.act_or_log(ShellAction::Theme(ThemeChoice::Palette(palette)));
                }
            }
            THEME_RESET => ctx.act_or_log(ShellAction::Theme(ThemeChoice::Reset)),
            WALLPAPER => {
                self.selected = index;
                if let Some(name) = ctx.state::<Shell>().and_then(|s| s.wallpapers.get(index)).cloned() {
                    ctx.act_or_log(ShellAction::Wallpaper(format!("set {name}")));
                }
            }
            WALLPAPER_NAV => match index {
                0 => ctx.act_or_log(ShellAction::Wallpaper("prev".into())),
                1 => ctx.act_or_log(ShellAction::Wallpaper("next".into())),
                _ => ctx.act_or_log(ShellAction::WallpaperPicker),
            },
            PROFILE => {
                if let Some(profile) = ctx.state::<Power>().and_then(|p| p.profiles.get(index)).cloned() {
                    ctx.act_or_log(PowerAction::SetProfile(profile));
                }
            }
            SESSION => {
                let Some(&(_, session)) = SESSIONS.get(index) else { return };
                // logging out, rebooting and shutting down take a second click
                if index >= 2 && self.armed != Some(index) {
                    self.armed = Some(index);
                    return;
                }
                self.armed = None;
                ctx.act_or_log(ShellAction::Session(session));
            }
            _ => {}
        }
    }

    /// Keys while the password prompt shows.
    fn prompt_key(&mut self, ctx: &mut Ctx<Self>, key: &Key) {
        let Some(prompt) = &mut self.prompt else { return };
        match key.code {
            KeyCode::Esc => self.prompt = None,
            KeyCode::Tab | KeyCode::BackTab if prompt.enterprise => prompt.field = 1 - prompt.field,
            KeyCode::Backspace => {
                let field = if prompt.field == 0 { &mut prompt.identity } else { &mut prompt.password };
                field.pop();
            }
            KeyCode::Enter if prompt.enterprise && prompt.field == 0 => prompt.field = 1,
            KeyCode::Enter => {
                let Some(prompt) = self.prompt.take() else { return };
                if prompt.enterprise {
                    let credentials = Enterprise { method: "peap".into(), identity: prompt.identity, password: prompt.password, phase2: None };
                    ctx.act_or_log(NetworkAction::ConnectEnterprise { ssid: prompt.ssid, credentials });
                } else {
                    ctx.act_or_log(NetworkAction::Connect { ssid: prompt.ssid, password: Some(prompt.password) });
                }
            }
            KeyCode::Char(c) if key.modifiers & (Key::CTRL | Key::ALT) == 0 => {
                let field = if prompt.field == 0 { &mut prompt.identity } else { &mut prompt.password };
                field.push(c);
            }
            _ => {}
        }
    }
}

// ---- drawing ----

/// Draws a slider `label ━━━━━──── 55%` across `rect`, returns the bar's rect.
fn draw_slider(buf: &mut Buffer, ui: &mut Ui, rect: Rect, icon: &str, value: f32, muted: bool, hit: u64) -> Rect {
    let theme = *ui.theme();
    let rect = rect.intersection(buf.area);
    if rect.width < 8 || rect.height == 0 {
        return Rect::default();
    }
    buf.set_stringn(rect.x, rect.y, format!(" {icon}"), 3, Style::new().fg(if muted { theme.dim } else { theme.accent }));
    let percent = format!("{:>4.0}%", value * 100.0);
    let bar = Rect::new(rect.x + 4, rect.y, rect.width.saturating_sub(4 + percent.len() as u16 + 1), 1);
    let filled = ((value.clamp(0.0, 1.0)) * f32::from(bar.width)).round() as u16;
    let color = if muted { theme.dim } else if value > 1.0 { theme.red } else { theme.accent };
    for x in 0..bar.width {
        let (symbol, style) = if x < filled { ("━", Style::new().fg(color)) } else { ("─", Style::new().fg(theme.border)) };
        buf.set_string(bar.x + x, bar.y, symbol, style);
    }
    buf.set_stringn(bar.right() + 1, rect.y, percent, rect.right().saturating_sub(bar.right() + 1) as usize, theme.dimmed());
    ui.hit(bar, hit);
    bar
}

/// The value of a click at column `x` on a slider's bar.
fn slider_value(bar: Rect, x: u16) -> f32 {
    (f32::from(x.saturating_sub(bar.x)) / f32::from(bar.width.saturating_sub(1).max(1))).clamp(0.0, 1.0)
}

/// A small header line.
fn heading(buf: &mut Buffer, y: u16, text: &str, theme: &Theme) {
    if y < buf.area.height {
        buf.set_stringn(1, y, text, buf.area.width.saturating_sub(1) as usize, Style::new().fg(theme.accent).add_modifier(Modifier::BOLD));
    }
}

impl ControlCenter {
    fn draw_tabs(&self, buf: &mut Buffer, ui: &mut Ui) {
        let theme = *ui.theme();
        let tabs = self.tabs();
        let width = buf.area.width;
        // names when they fit, icons otherwise
        let named: u16 = tabs.iter().map(|t| t.name().chars().count() as u16 + 3).sum();
        let mut x = 0;
        for (i, tab) in tabs.iter().enumerate() {
            // the current tab is named when not all fit
            let label = if named <= width {
                format!(" {} ", tab.name())
            } else if i == self.tab {
                format!(" {} {} ", tab.icon(&theme), tab.name())
            } else {
                format!(" {} ", tab.icon(&theme))
            };
            let w = label.chars().count() as u16;
            let rect = Rect::new(x, 0, w, 1).intersection(buf.area);
            if rect.is_empty() {
                break;
            }
            let style = if i == self.tab { Style::new().fg(theme.bg).bg(theme.accent).add_modifier(Modifier::BOLD) } else if ui.hovered(rect) { theme.hover() } else { theme.dimmed() };
            buf.set_stringn(rect.x, 0, label, rect.width as usize, style);
            ui.hit(rect, id(TAB, i));
            x += w;
        }
        if buf.area.height > 1 {
            buf.set_stringn(0, 1, "─".repeat(width as usize), width as usize, Style::new().fg(theme.border));
        }
    }

    fn draw_home(&mut self, ctx: &Ctx<Self>, buf: &mut Buffer, ui: &mut Ui) {
        let theme = *ui.theme();
        let area = buf.area;
        let mut y = 2;
        // who and when
        let shell = ctx.state::<Shell>();
        let who = shell.map(|s| format!(" {}@{}", s.user, s.host)).unwrap_or_default();
        let now = Local::now().format("%a %d %b  %H:%M").to_string();
        if y < area.height {
            buf.set_stringn(0, y, &who, area.width as usize, Style::new().fg(theme.fg).add_modifier(Modifier::BOLD));
            let x = area.width.saturating_sub(now.chars().count() as u16 + 1);
            buf.set_stringn(x, y, &now, area.width.saturating_sub(x) as usize, theme.dimmed());
        }
        y += 2;
        // quick toggles, four per row
        let per_row = 4u16;
        let cell = (area.width.saturating_sub(1) / per_row).max(1);
        for (i, toggle) in TOGGLES.iter().enumerate() {
            let (row, col) = (i as u16 / per_row, i as u16 % per_row);
            let rect = Rect::new(1 + col * cell, y + row * 2, cell.saturating_sub(1), 1).intersection(area);
            if rect.is_empty() {
                continue;
            }
            let (on, label) = self.toggle_on(ctx, *toggle);
            let style = match (on, ui.hovered(rect)) {
                (true, _) => Style::new().fg(theme.bg).bg(theme.accent).add_modifier(Modifier::BOLD),
                (false, true) => theme.hover(),
                (false, false) => Style::new().fg(theme.fg).bg(theme.surface),
            };
            buf.set_style(rect, style);
            let text = ellipsize(&label, rect.width.saturating_sub(2) as usize);
            let x = rect.x + rect.width.saturating_sub(text.chars().count() as u16) / 2;
            buf.set_stringn(x, rect.y, text, rect.right().saturating_sub(x) as usize, style);
            ui.hit(rect, id(TOGGLE, i));
        }
        y += 4;
        // sliders
        self.bars.clear();
        for (i, slider) in SLIDERS.iter().enumerate() {
            let Some((value, muted, icon)) = self.slider(ctx, *slider) else { continue };
            if y >= area.height {
                break;
            }
            let bar = draw_slider(buf, ui, Rect::new(0, y, area.width, 1), icon, value, muted, id(SLIDER, i));
            if i < 2 {
                ui.hit(Rect::new(0, y, 3, 1).intersection(area), id(MUTE, i));
            }
            self.bars.push((id(SLIDER, i), bar));
            y += 1;
        }
        y += 1;
        // what plays
        if let Some(player) = ctx.state::<Media>().and_then(|m| m.players.iter().find(|p| Some(&p.id) == m.current.as_ref()).or(m.players.first())) {
            if y < area.height {
                let icons = theme.icons();
                let title = format!(" {} {} — {}", icons.music, player.title, player.artist);
                buf.set_stringn(0, y, ellipsize(&title, area.width.saturating_sub(12) as usize), area.width as usize, theme.text());
                let mut x = area.width.saturating_sub(11);
                for (i, glyph) in [icons.prev, if player.status == "Playing" { icons.pause } else { icons.play }, icons.next].iter().enumerate() {
                    x += ui.button(buf, x, y, glyph, id(MEDIA, i), false);
                }
            }
            y += 2;
        }
        // the weather and what comes
        if let Some(Ok(report)) = &self.weather
            && y < area.height
        {
            let (glyph, text) = describe(report.code);
            let line = format!(" {glyph} {:.0}°  {text} in {}", report.temperature, report.place);
            buf.set_stringn(0, y, ellipsize(&line, area.width as usize), area.width as usize, theme.text());
            y += 1;
        }
        for event in self.upcoming().take(3) {
            if y >= area.height {
                break;
            }
            let when = if event.all_day { event.start.format("%a %d").to_string() } else { event.start.format("%a %d %H:%M").to_string() };
            let line = Line::from(vec![Span::styled(format!(" {} ", theme.icons().calendar), Style::new().fg(theme.accent)), ui.dim(format!("{when}  ")), ui.text(event.summary.clone())]);
            buf.set_line(0, y, &line, area.width);
            y += 1;
        }
    }

    fn draw_audio(&self, ctx: &Ctx<Self>, buf: &mut Buffer, ui: &mut Ui) {
        let theme = *ui.theme();
        let area = buf.area;
        let Some(audio) = ctx.state::<Audio>() else { return };
        if !audio.available {
            heading(buf, 3, "PipeWire isn't running", &theme);
            return;
        }
        let mut y = 2;
        let mut row = 0;
        for (title, list, kind) in [("outputs", &audio.sinks, SINK), ("inputs", &audio.sources, SOURCE)] {
            heading(buf, y, title, &theme);
            y += 1;
            for (i, device) in list.iter().enumerate() {
                if y >= area.height {
                    return;
                }
                let mark = if device.is_default { Span::styled(" ● ", Style::new().fg(theme.green)) } else { ui.dim(" ○ ") };
                let volume = if device.muted { "muted".to_string() } else { format!("{:.0}%", device.volume * 100.0) };
                let name = ellipsize(&device.description, (area.width as usize).saturating_sub(12));
                ui.row(buf, Rect::new(0, y, area.width, 1), Line::from(vec![mark, ui.text(name), ui.dim(format!("  {volume}"))]), id(kind, i), row == self.selected);
                y += 1;
                row += 1;
            }
            y += 1;
        }
        heading(buf, y, "applications", &theme);
        y += 1;
        for (i, stream) in audio.streams.iter().enumerate() {
            if y >= area.height {
                return;
            }
            let dir = if stream.direction == Direction::Record { theme.icons().mic } else { theme.icons().volume };
            let label = format!(" {dir} {}", ellipsize(&format!("{}: {}", stream.app, stream.title), (area.width as usize).saturating_sub(10)));
            let volume = if stream.muted { "muted".to_string() } else { format!("{:.0}%", stream.volume * 100.0) };
            ui.row(buf, Rect::new(0, y, area.width, 1), Line::from(vec![ui.text(label), ui.dim(format!("  {volume}"))]), id(STREAM, i), false);
            y += 1;
        }
        if audio.streams.is_empty() && y < area.height {
            buf.set_stringn(1, y, "no application plays or records", area.width as usize, theme.dimmed());
        }
    }

    fn draw_network(&self, ctx: &Ctx<Self>, buf: &mut Buffer, ui: &mut Ui) {
        let theme = *ui.theme();
        let area = buf.area;
        let Some(net) = ctx.state::<Network>() else { return };
        if !net.available {
            heading(buf, 3, "NetworkManager isn't running", &theme);
            return;
        }
        let mut y = 2;
        if let Some(prompt) = &self.prompt {
            heading(buf, y, &format!("connect to {}", prompt.ssid), &theme);
            y += 2;
            let mut fields = Vec::new();
            if prompt.enterprise {
                fields.push(("identity", prompt.identity.clone(), 0));
            }
            fields.push(("password", "•".repeat(prompt.password.chars().count()), 1));
            for (label, value, field) in fields {
                let cursor = if prompt.field == field { "▏" } else { "" };
                let style = if prompt.field == field { Style::new().fg(theme.accent) } else { theme.dimmed() };
                buf.set_line(1, y, &Line::from(vec![Span::styled(format!("{label:<10}"), style), ui.text(value), Span::styled(cursor, Style::new().fg(theme.accent))]), area.width.saturating_sub(1));
                y += 1;
            }
            if y + 1 < area.height {
                buf.set_stringn(1, y + 1, "enter connect · tab next field · esc cancel", area.width as usize, theme.dimmed());
            }
            return;
        }
        let toggle = ui.button(buf, 1, y, if net.wifi_enabled { "wifi on" } else { "wifi off" }, id(TOGGLE, 0), net.wifi_enabled);
        if let Some(message) = &net.message {
            buf.set_stringn(toggle + 2, y, ellipsize(message, area.width.saturating_sub(toggle + 3) as usize), area.width as usize, Style::new().fg(theme.yellow));
        }
        y += 2;
        heading(buf, y, "networks", &theme);
        y += 1;
        let mut aps: Vec<(usize, _)> = net.access_points.iter().enumerate().collect();
        aps.sort_by_key(|(_, ap)| (!ap.in_use, std::cmp::Reverse(ap.signal)));
        let list_end = area.height.saturating_sub(4 + net.vpns.len() as u16);
        for (row, (i, ap)) in aps.iter().enumerate() {
            if y >= list_end.max(y.min(area.height)) || y >= area.height {
                break;
            }
            let mark = if ap.in_use { Span::styled(" ● ", Style::new().fg(theme.green)) } else { ui.dim(" ○ ") };
            // the icon set's lock: a wide emoji here left its right half
            // on screen after switching tabs
            let lock = if ap.enterprise { " 802.1X".to_string() } else if ap.secure { format!(" {}", theme.icons().lock) } else { String::new() };
            let saved = if ap.saved && !ap.in_use { " saved" } else { "" };
            let line = Line::from(vec![mark, ui.text(ellipsize(&ap.ssid, (area.width as usize).saturating_sub(22))), ui.dim(format!("  {}%{lock}{saved}", ap.signal))]);
            ui.row(buf, Rect::new(0, y, area.width, 1), line, id(AP, *i), row == self.selected);
            y += 1;
        }
        if net.access_points.is_empty() && y < area.height {
            buf.set_stringn(1, y, if net.wifi_enabled { "scanning…" } else { "wifi is off" }, area.width as usize, theme.dimmed());
            y += 1;
        }
        y += 1;
        if y < area.height && (!net.vpns.is_empty() || self.params.hotspot_password.len() >= 8) {
            heading(buf, y, "vpn and hotspot", &theme);
            y += 1;
        }
        for (i, vpn) in net.vpns.iter().enumerate() {
            if y >= area.height {
                break;
            }
            let mark = if vpn.active { Span::styled(" ● ", Style::new().fg(theme.green)) } else { ui.dim(" ○ ") };
            ui.row(buf, Rect::new(0, y, area.width, 1), Line::from(vec![mark, ui.text(vpn.name.clone()), ui.dim(format!("  {}", vpn.kind))]), id(VPN, i), false);
            y += 1;
        }
        if self.params.hotspot_password.len() >= 8 && y < area.height {
            let mark = if net.hotspot { Span::styled(" ● ", Style::new().fg(theme.green)) } else { ui.dim(" ○ ") };
            let line = Line::from(vec![mark, ui.text(format!("hotspot {}", self.params.hotspot_ssid))]);
            ui.row(buf, Rect::new(0, y, area.width, 1), line, id(VPN, net.vpns.len()), false);
        }
    }

    fn draw_bluetooth(&self, ctx: &Ctx<Self>, buf: &mut Buffer, ui: &mut Ui) {
        let theme = *ui.theme();
        let area = buf.area;
        let Some(bt) = ctx.state::<Bluetooth>() else { return };
        if !bt.available {
            heading(buf, 3, "no bluetooth adapter", &theme);
            return;
        }
        let mut y = 2;
        let w = ui.button(buf, 1, y, if bt.powered { "bluetooth on" } else { "bluetooth off" }, id(TOGGLE, 1), bt.powered);
        if bt.discovering {
            buf.set_stringn(w + 2, y, "searching…", area.width as usize, theme.dimmed());
        }
        y += 2;
        for (i, device) in bt.devices.iter().enumerate() {
            if y >= area.height {
                break;
            }
            let mark = if device.connected { Span::styled(" ● ", Style::new().fg(theme.green)) } else { ui.dim(" ○ ") };
            let battery = device.battery.map(|b| format!(" {b}%")).unwrap_or_default();
            let buttons_w = 26;
            let name = ellipsize(&device.name, (area.width as usize).saturating_sub(buttons_w + 8));
            ui.row(buf, Rect::new(0, y, area.width.saturating_sub(buttons_w as u16), 1), Line::from(vec![mark, ui.text(name), ui.dim(battery)]), id(BT, i), i == self.selected);
            let mut x = area.width.saturating_sub(buttons_w as u16);
            if !device.paired {
                x += ui.button(buf, x, y, "pair", id(BT_PAIR, i), false) + 1;
            }
            x += ui.button(buf, x, y, if device.trusted { "trusted" } else { "trust" }, id(BT_TRUST, i), device.trusted) + 1;
            if device.paired {
                ui.button(buf, x, y, "forget", id(BT_FORGET, i), false);
            }
            y += 1;
        }
        if bt.devices.is_empty() && y < area.height {
            buf.set_stringn(1, y, if bt.powered { "no devices yet" } else { "bluetooth is off" }, area.width as usize, theme.dimmed());
        }
    }

    fn draw_weather(&self, buf: &mut Buffer, ui: &mut Ui) {
        let theme = *ui.theme();
        let area = buf.area;
        let report = match &self.weather {
            Some(Ok(report)) => report,
            Some(Err(e)) => return heading(buf, 3, &format!("no weather: {e}"), &theme),
            None => return heading(buf, 3, "fetching the weather…", &theme),
        };
        let (glyph, text) = describe(report.code);
        heading(buf, 3, &format!("{}  {glyph} {:.0}°  {text}  ·  wind {:.0} km/h", report.place, report.temperature, report.wind), &theme);
        for (i, day) in report.days.iter().enumerate() {
            let y = 5 + i as u16;
            if y >= area.height {
                break;
            }
            let name = NaiveDate::parse_from_str(&day.date, "%Y-%m-%d").map(|d| d.format("%a %d").to_string()).unwrap_or_else(|_| day.date.clone());
            let (glyph, text) = describe(day.code);
            let line = Line::from(vec![ui.dim(format!(" {name:<8}")), ui.text(format!("{glyph} {text:<15}")), Span::styled(format!("{:>4.0}°", day.max), Style::new().fg(theme.red)), ui.dim(" / "), Span::styled(format!("{:.0}°", day.min), Style::new().fg(theme.blue))]);
            buf.set_line(0, y, &line, area.width);
        }
    }

    /// neofetch: the distribution's logo beside `user@host` and the facts,
    /// with the theme's colors below.
    fn draw_fetch(&self, ctx: &Ctx<Self>, buf: &mut Buffer, ui: &mut Ui) {
        let theme = *ui.theme();
        let area = buf.area;
        let f = &self.fetch;
        let (lines, nixos) = logo(&f.os_id);
        let logo_w = lines.iter().map(|l| l.chars().count()).max().unwrap_or(0) as u16;
        // the logo beside the facts when both fit, else the facts alone
        let beside = area.width >= logo_w + 34;
        let top = 3;
        if beside {
            for (i, line) in lines.iter().enumerate() {
                let y = top + i as u16;
                if y >= area.height {
                    break;
                }
                // neofetch draws NixOS in two blues, alternating lambdas
                let spans: Vec<Span> = if nixos {
                    line.chars().map(|c| Span::styled(c.to_string(), Style::new().fg(if c == '/' { theme.blue } else { theme.cyan }).add_modifier(Modifier::BOLD))).collect()
                } else {
                    vec![Span::styled(line.to_string(), Style::new().fg(theme.fg).add_modifier(Modifier::BOLD))]
                };
                buf.set_line(2, y, &Line::from(spans), area.width.saturating_sub(2));
            }
        }
        let x = if beside { logo_w + 5 } else { 1 };
        let w = area.width.saturating_sub(x);
        let shell = ctx.state::<Shell>();
        let who = shell.map(|s| format!("{}@{}", s.user, s.host)).unwrap_or_default();
        let wm = ctx.state::<Compositor>().map(|c| c.name.clone()).unwrap_or_default();
        let resolution = ctx.state::<Outputs>().map(|o| o.0.iter().map(|o| format!("{}x{}", o.width, o.height)).collect::<Vec<_>>().join(", ")).unwrap_or_default();
        let percent = |(used, total): (u64, u64)| (used * 100).checked_div(total).unwrap_or(0);
        let rows: Vec<(&str, String)> = vec![
            ("OS", f.os.clone()),
            ("Host", f.host.clone()),
            ("Kernel", f.kernel.clone()),
            ("Uptime", duration(f.uptime)),
            ("Shell", f.shell.clone()),
            ("WM", wm),
            ("Resolution", resolution),
            ("CPU", f.cpu.clone()),
            ("GPU", f.gpu.clone()),
            ("Memory", format!("{} / {} ({}%)", bytes(f.memory.0), bytes(f.memory.1), percent(f.memory))),
            ("Swap", if f.swap.1 > 0 { format!("{} / {} ({}%)", bytes(f.swap.0), bytes(f.swap.1), percent(f.swap)) } else { String::new() }),
        ];
        let mut y = top;
        if y < area.height {
            buf.set_stringn(x, y, &who, w as usize, Style::new().fg(theme.accent).add_modifier(Modifier::BOLD));
            y += 1;
        }
        if y < area.height {
            buf.set_stringn(x, y, "─".repeat(who.chars().count()), w as usize, Style::new().fg(theme.border));
            y += 1;
        }
        for (label, value) in rows.into_iter().filter(|(_, v)| !v.is_empty()) {
            if y >= area.height {
                return;
            }
            let line = Line::from(vec![Span::styled(format!("{label}: "), Style::new().fg(theme.accent).add_modifier(Modifier::BOLD)), ui.text(ellipsize(&value, (w as usize).saturating_sub(label.len() + 2)))]);
            buf.set_line(x, y, &line, w);
            y += 1;
        }
        // the palette, as neofetch ends
        y += 1;
        for (row, colors) in [[theme.bg, theme.red, theme.green, theme.yellow, theme.blue, theme.magenta, theme.cyan, theme.fg], [theme.surface, theme.accent, theme.border, theme.dim, theme.blue, theme.magenta, theme.cyan, theme.fg]].iter().enumerate() {
            let y = y + row as u16;
            if y >= area.height {
                return;
            }
            for (i, color) in colors.iter().enumerate() {
                let cx = x + i as u16 * 3;
                if cx + 3 > area.width {
                    break;
                }
                buf.set_string(cx, y, "   ", Style::new().bg(*color));
            }
        }
    }

    /// Dark, light or by the schedule, and the palettes with their colors.
    fn draw_theme(&self, ctx: &Ctx<Self>, buf: &mut Buffer, ui: &mut Ui) {
        let theme = *ui.theme();
        let area = buf.area;
        let Some(shell) = ctx.state::<Shell>() else { return };
        let mut y = 2;
        if y < area.height {
            buf.set_stringn(1, y, "mode", 6, theme.dimmed());
            let mut x = 7;
            for (i, mode) in MODES.iter().enumerate() {
                x += ui.button(buf, x, y, mode, id(THEME_MODE, i), shell.theme_mode == *mode) + 1;
            }
            if shell.theme_chosen {
                let label = "back to config";
                ui.button(buf, area.width.saturating_sub(label.len() as u16 + 3), y, label, id(THEME_RESET, 0), false);
            }
        }
        y += 2;
        heading(buf, y, "palettes", &theme);
        y += 1;
        let rows = area.height.saturating_sub(y) as usize;
        let first = self.selected.saturating_sub(rows.saturating_sub(1)).min(shell.palettes.len().saturating_sub(rows));
        let swatches = 9 * 2;
        for (i, palette) in shell.palettes.iter().enumerate().skip(first).take(rows) {
            let in_use = palette.name == shell.palette || palette.family == shell.palette;
            let mark = if in_use { Span::styled(" ● ", Style::new().fg(theme.green)) } else { ui.dim(" ○ ") };
            let kind = if palette.name == "wallpaper" { "from the wallpaper" } else if palette.dark { "" } else { "light" };
            let name_w = (area.width as usize).saturating_sub(swatches + 6);
            let line = Line::from(vec![mark, ui.text(format!("{:<w$}", ellipsize(&palette.name, name_w.saturating_sub(kind.len() + 1)), w = name_w.saturating_sub(kind.len()))), ui.dim(kind.to_string())]);
            let rect = Rect::new(0, y, area.width, 1);
            ui.row(buf, rect, line, id(PALETTE, i), i == self.selected);
            // the colors, as blocks
            let x0 = area.width.saturating_sub(swatches as u16 + 1);
            for (k, color) in palette.colors.iter().enumerate() {
                let x = x0 + k as u16 * 2;
                if x + 2 <= area.width {
                    let c = Color::Rgb((color >> 16) as u8, (color >> 8) as u8, *color as u8);
                    buf.set_string(x, y, "██", Style::new().fg(c));
                }
            }
            y += 1;
        }
    }

    /// The wallpaper in use, previous and next, the picker, and every
    /// wallpaper to choose from.
    fn draw_wallpaper(&self, ctx: &Ctx<Self>, buf: &mut Buffer, ui: &mut Ui) {
        let theme = *ui.theme();
        let area = buf.area;
        let Some(shell) = ctx.state::<Shell>() else { return };
        let mut y = 2;
        if y < area.height {
            let buttons = ["◀ prev", "next ▶", "picker"];
            let width: u16 = buttons.iter().map(|b| b.chars().count() as u16 + 3).sum();
            buf.set_line(1, y, &Line::from(vec![ui.dim("now  "), Span::styled(shell.wallpaper.clone(), theme.text().add_modifier(Modifier::BOLD))]), area.width.saturating_sub(width + 2));
            let mut x = area.width.saturating_sub(width);
            for (i, label) in buttons.iter().enumerate() {
                x += ui.button(buf, x, y, label, id(WALLPAPER_NAV, i), false) + 1;
            }
        }
        y += 2;
        heading(buf, y, "wallpapers", &theme);
        y += 1;
        let rows = area.height.saturating_sub(y) as usize;
        let first = self.selected.saturating_sub(rows.saturating_sub(1)).min(shell.wallpapers.len().saturating_sub(rows));
        for (i, name) in shell.wallpapers.iter().enumerate().skip(first).take(rows) {
            let mark = if *name == shell.wallpaper { Span::styled(" ● ", Style::new().fg(theme.green)) } else { ui.dim(" ○ ") };
            let line = Line::from(vec![mark, ui.text(ellipsize(name, (area.width as usize).saturating_sub(4)))]);
            ui.row(buf, Rect::new(0, y, area.width, 1), line, id(WALLPAPER, i), i == self.selected);
            y += 1;
        }
        if shell.wallpapers.is_empty() && y < area.height {
            buf.set_stringn(1, y, "no wallpapers", area.width as usize, theme.dimmed());
        }
    }

    fn draw_power(&self, ctx: &Ctx<Self>, buf: &mut Buffer, ui: &mut Ui) {
        let theme = *ui.theme();
        let area = buf.area;
        let mut y = 2;
        if let Some(power) = ctx.state::<Power>() {
            for battery in &power.batteries {
                if y >= area.height {
                    break;
                }
                let time = battery.time_to_empty.filter(|_| battery.state == "discharging").or(battery.time_to_full).map(|t| format!("  {} left", duration(t))).unwrap_or_default();
                let label = format!(" {} {:.0}%  {}{time}", if battery.state == "charging" { theme.icons().charging } else { theme.icons().battery }, battery.percent, battery.state);
                let health = battery.capacity.map(|c| format!("  health {c:.0}%")).unwrap_or_default();
                let name = if battery.system { health } else { format!("  {}{health}", battery.name) };
                let color = if battery.percent < 15.0 { theme.red } else { theme.fg };
                buf.set_line(0, y, &Line::from(vec![Span::styled(label, Style::new().fg(color)), ui.dim(name)]), area.width);
                y += 1;
            }
            if power.batteries.is_empty() && y < area.height {
                buf.set_stringn(1, y, "no battery: on mains power", area.width as usize, theme.dimmed());
                y += 1;
            }
            y += 1;
            if !power.profiles.is_empty() && y < area.height {
                heading(buf, y, "power profile", &theme);
                y += 1;
                let mut x = 1;
                for (i, profile) in power.profiles.iter().enumerate() {
                    x += ui.button(buf, x, y, profile, id(PROFILE, i), power.profile.as_ref() == Some(profile)) + 1;
                }
                y += 2;
            }
        }
        if y < area.height {
            heading(buf, y, "session", &theme);
            y += 1;
            let mut x = 1;
            for (i, (label, _)) in SESSIONS.iter().enumerate() {
                let label = if self.armed == Some(i) { format!("{label}?") } else { label.to_string() };
                let w = label.chars().count() as u16 + 2;
                if x + w > area.width {
                    x = 1;
                    y += 1;
                }
                x += ui.button(buf, x, y, &label, id(SESSION, i), self.armed == Some(i)) + 1;
            }
        }
    }
}

impl RashellWidget for ControlCenter {
    type Message = Message;

    fn new(ctx: &mut Ctx<Self>) -> Self {
        ctx.subscribe::<Network>();
        ctx.subscribe::<Bluetooth>();
        ctx.subscribe::<Audio>();
        ctx.subscribe::<Media>();
        ctx.subscribe::<Notifications>();
        ctx.subscribe::<Power>();
        ctx.subscribe::<Brightness>();
        ctx.subscribe::<Shell>();
        ctx.subscribe::<Calendar>();
        ctx.subscribe::<Compositor>();
        ctx.subscribe::<Outputs>();
        ctx.every(Duration::from_secs(1));
        ControlCenter {
            params: ctx.params().unwrap_or_default(),
            tab: 0,
            selected: 0,
            bars: Vec::new(),
            weather: None,
            weather_at: None,
            events: Vec::new(),
            fetch: Fetch::default(),
            prompt: None,
            armed: None,
            scanning: (false, false),
        }
    }

    fn update(&mut self, ctx: &mut Ctx<Self>, event: Event<Message>) -> Redraw {
        let popup = |ctx: &Ctx<Self>, s: SurfaceId| ctx.surface(s).is_some_and(SurfaceInfo::is_popup);
        match event {
            Event::Message(Message::Weather(report)) => {
                self.weather = Some(report);
                Redraw::Yes
            }
            Event::Timer(_) => {
                if !self.open(ctx) || self.current() != Tab::Fetch {
                    return Redraw::No;
                }
                self.fetch.sample();
                Redraw::Yes
            }
            Event::State(_) => {
                self.take_events(ctx);
                Redraw::Yes
            }
            Event::Theme => Redraw::Yes,
            Event::Params => {
                self.params = ctx.params().unwrap_or_default();
                self.weather_at = None;
                Redraw::Yes
            }
            Event::SurfaceOpened(s) if popup(ctx, s) => {
                self.refresh(ctx);
                self.fetch.sample();
                self.follow_scans(ctx);
                Redraw::Yes
            }
            Event::SurfaceClosed(_) => {
                self.prompt = None;
                self.armed = None;
                self.follow_scans(ctx);
                Redraw::No
            }
            Event::Click { surface, hit, button, pos } if popup(ctx, surface) => {
                if let Some(hit) = hit {
                    self.click(ctx, hit, button, pos);
                }
                Redraw::Yes
            }
            Event::Scroll { surface, hit, steps, .. } if popup(ctx, surface) => {
                match hit.map(split_id) {
                    Some((SLIDER, i)) => {
                        if let Some(&slider) = SLIDERS.get(i) {
                            self.nudge(ctx, slider, -steps);
                        }
                    }
                    Some((STREAM, i)) => {
                        if let Some(stream) = ctx.state::<Audio>().and_then(|a| a.streams.get(i)) {
                            ctx.act_or_log(AudioAction::ChangeVolume(Target::Node(stream.id), -steps as f32 * 0.05));
                        }
                    }
                    Some((SINK | SOURCE, i)) => {
                        let audio = ctx.state::<Audio>();
                        let device = match hit.map(split_id) {
                            Some((SINK, _)) => audio.and_then(|a| a.sinks.get(i)),
                            _ => audio.and_then(|a| a.sources.get(i)),
                        };
                        if let Some(device) = device {
                            ctx.act_or_log(AudioAction::ChangeVolume(Target::Node(device.id), -steps as f32 * 0.05));
                        }
                    }
                    _ => {
                        let len = self.list_len(ctx);
                        self.selected = (self.selected as i32 + steps).clamp(0, len.saturating_sub(1) as i32) as usize;
                    }
                }
                Redraw::Yes
            }
            Event::Key { key, .. } => {
                if self.prompt.is_some() {
                    self.prompt_key(ctx, &key);
                    return Redraw::Yes;
                }
                let tabs = self.tabs().len();
                let len = self.list_len(ctx);
                match key.code {
                    KeyCode::Esc => {
                        let open: Vec<_> = ctx.popups().map(|p| p.id).collect();
                        open.into_iter().for_each(|p| ctx.close_popup(p));
                    }
                    KeyCode::Tab => self.switch(ctx, (self.tab + 1) % tabs),
                    KeyCode::BackTab => self.switch(ctx, (self.tab + tabs - 1) % tabs),
                    KeyCode::Char(c @ '0'..='9') => {
                        let n = if c == '0' { 9 } else { c as usize - '1' as usize };
                        if n < tabs {
                            self.switch(ctx, n);
                        }
                    }
                    KeyCode::Up | KeyCode::Char('k') => self.selected = self.selected.saturating_sub(1),
                    KeyCode::Down | KeyCode::Char('j') => self.selected = (self.selected + 1).min(len.saturating_sub(1)),
                    KeyCode::Enter => self.choose(ctx),
                    KeyCode::Char('p') if self.current() == Tab::Bluetooth => self.click(ctx, id(BT_PAIR, self.selected), Button::Left, Position::default()),
                    KeyCode::Char('t') if self.current() == Tab::Bluetooth => self.click(ctx, id(BT_TRUST, self.selected), Button::Left, Position::default()),
                    KeyCode::Char('x') | KeyCode::Delete if self.current() == Tab::Bluetooth => {
                        self.click(ctx, id(BT_FORGET, self.selected), Button::Left, Position::default())
                    }
                    _ => return Redraw::No,
                }
                Redraw::Yes
            }
            Event::Click { .. } | Event::Activate { .. } => {
                let spec = self.spec();
                ctx.toggle_popup(spec);
                Redraw::No
            }
            _ => Redraw::No,
        }
    }

    fn size(&self, ctx: &Ctx<Self>, surface: &SurfaceInfo) -> (u16, u16) {
        if surface.is_popup() {
            return surface.max;
        }
        surface.extent(&[Span::raw(format!(" {} ", ctx.theme().icons().settings))])
    }

    fn render(&mut self, ctx: &Ctx<Self>, surface: &SurfaceInfo, buf: &mut Buffer, ui: &mut Ui) {
        if !surface.is_popup() {
            let theme = *ui.theme();
            ui.segment(buf, 0, 0, &[Span::styled(format!(" {} ", theme.icons().settings), Style::new().fg(theme.accent))], Some(0));
            return;
        }
        if buf.area.is_empty() {
            return;
        }
        self.draw_tabs(buf, ui);
        match self.current() {
            Tab::Home => self.draw_home(ctx, buf, ui),
            Tab::Audio => self.draw_audio(ctx, buf, ui),
            Tab::Fetch => self.draw_fetch(ctx, buf, ui),
            Tab::Theme => self.draw_theme(ctx, buf, ui),
            Tab::Wallpaper => self.draw_wallpaper(ctx, buf, ui),
            Tab::Network => self.draw_network(ctx, buf, ui),
            Tab::Bluetooth => self.draw_bluetooth(ctx, buf, ui),
            Tab::Weather => self.draw_weather(buf, ui),
            Tab::Power => self.draw_power(ctx, buf, ui),
        }
    }
}

fn main() {
    rashell_widget::run::<ControlCenter>();
}

#[cfg(test)]
mod tests {
    use super::*;
    use rashell_widget::api::StateUpdate;
    use rashell_widget::testing::Harness;

    fn events() -> Vec<CalEvent> {
        let at = |y, m, d, h| NaiveDate::from_ymd_opt(y, m, d).unwrap().and_hms_opt(h, 0, 0).unwrap();
        vec![CalEvent { start: at(2026, 12, 10, 14), all_day: false, summary: "Dentist".into() }, CalEvent { start: at(2026, 12, 24, 0), all_day: true, summary: "Christmas".into() }]
    }

    #[test]
    fn hit_ids_round_trip() {
        assert_eq!(split_id(id(BT_TRUST, 7)), (BT_TRUST, 7));
        assert_eq!(duration(3 * 3600 + 120), "3h 02m");
    }

    fn theme_icons() -> &'static rashell_widget::icons::Icons {
        Theme::default().icons()
    }

    #[test]
    fn home_tab_shows_toggles_and_sliders() {
        use rashell_widget::api::audio::Device;
        use rashell_widget::testing::text;
        let device = |id, volume| Device { id, name: format!("dev{id}"), description: "Speakers".into(), volume, muted: false, is_default: true };
        let mut h = Harness::<ControlCenter>::new("{}");
        h.state(StateUpdate::Shell(Shell { user: "me".into(), host: "box".into(), caffeine: true, ..Default::default() }));
        h.state(StateUpdate::Audio(Audio { available: true, sinks: vec![device(1, 0.5)], sources: vec![device(2, 1.0)], ..Default::default() }));
        let popup = h.open(SurfaceKind::Popup { parent: None, output: None }, (62, 30));
        let rows = text(&h.render(popup));
        if std::env::var_os("SHOW").is_some() {
            println!("{}", rows.join("\n"));
        }
        assert!(rows[0].contains("home") && rows[0].contains(theme_icons().volume), "{}", rows[0]);
        assert!(!rows[0].contains("calendar") && !rows[0].contains("notifications"), "{}", rows[0]);
        assert!(rows.iter().any(|r| r.contains("Wi-Fi")) && rows.iter().any(|r| r.contains("Awake")));
        assert!(rows.iter().any(|r| r.contains("50%")) && rows.iter().any(|r| r.contains("100%")));
        // clicks on a bar map to values
        let (_, bar) = h.widget().bars[0];
        assert!(bar.width > 10);
        assert_eq!(slider_value(bar, bar.x), 0.0);
        assert_eq!(slider_value(bar, bar.right() - 1), 1.0);
        assert!((slider_value(bar, bar.x + (bar.width - 1) / 2) - 0.5).abs() < 0.05);
    }

    #[test]
    fn draws_every_tab_at_any_size() {
        let states = [
            StateUpdate::Shell(Shell { user: "me".into(), host: "box".into(), ..Default::default() }),
            StateUpdate::Network(Network { available: true, wifi_enabled: true, ..Default::default() }),
            StateUpdate::Bluetooth(Bluetooth { available: true, powered: true, ..Default::default() }),
            StateUpdate::Audio(Audio { available: true, ..Default::default() }),
            StateUpdate::Notifications(Notifications { available: true, ..Default::default() }),
        ];
        for tab in 0..TABS.len() {
            let mut h = Harness::<ControlCenter>::new("{}");
            for state in states.clone() {
                h.state(state);
            }
            h.widget_mut().tab = tab;
            h.widget_mut().events = events();
            h.widget_mut().weather = Some(Err("offline".into()));
            h.widget_mut().fetch.sample();
            h.assert_any_size().assert_popup_any_size();
        }
    }

    #[test]
    fn fetch_tab_reads_the_system() {
        let release = "NAME=NixOS\nID=nixos\nPRETTY_NAME=\"NixOS 26.05 (Yarara)\"\n";
        assert_eq!(os_release(release, "ID").as_deref(), Some("nixos"));
        assert_eq!(os_release(release, "PRETTY_NAME").as_deref(), Some("NixOS 26.05 (Yarara)"));
        assert_eq!(os_release(release, "VERSION"), None);
        assert!(logo("nixos").1 && !logo("arch").1);
        assert_eq!(bytes(3 * 1024 * 1024 * 1024 / 2), "1.5G");
        // the real system: something for each fact this machine has
        let mut h = Harness::<ControlCenter>::new(r#"{"tabs":["system"]}"#);
        h.state(StateUpdate::Shell(Shell { user: "me".into(), host: "box".into(), ..Default::default() }));
        assert_eq!(h.widget().current(), Tab::Fetch, "`system` still names it");
        h.widget_mut().fetch.sample();
        let popup = h.open(SurfaceKind::Popup { parent: None, output: None }, (62, 30));
        let shown = rashell_widget::testing::text(&h.render(popup)).join("\n");
        if std::env::var_os("SHOW").is_some() {
            println!("{shown}");
        }
        assert!(shown.contains("me@box") && shown.contains("Kernel: Linux") && shown.contains("Memory:"), "{shown}");
    }

    #[test]
    fn theme_and_wallpaper_tabs() {
        use rashell_widget::api::PaletteInfo;
        use rashell_widget::testing::text;
        let palette = |name: &str, dark| PaletteInfo { name: name.into(), family: name.into(), dark, colors: vec![0x112233; 9] };
        let shell = Shell {
            palettes: (0..30).map(|i| palette(&format!("palette-{i}"), i % 2 == 0)).collect(),
            palette: "palette-3".into(),
            theme_mode: "light".into(),
            theme_chosen: true,
            wallpaper: "fire".into(),
            wallpapers: vec!["matrix".into(), "fire".into(), "Screenshot from 12-30.png".into()],
            ..Default::default()
        };
        let mut h = Harness::<ControlCenter>::new(r#"{"tabs":["theme","wallpaper"]}"#);
        h.state(StateUpdate::Shell(shell));
        let popup = h.open(SurfaceKind::Popup { parent: None, output: None }, (62, 20));
        let rows = text(&h.render(popup));
        if std::env::var_os("SHOW").is_some() {
            println!("{}", rows.join("\n"));
        }
        assert!(rows.iter().any(|r| r.contains("[light]") && r.contains("back to config")), "{rows:?}");
        assert!(rows.iter().any(|r| r.contains("●") && r.contains("palette-3")));
        // the selection scrolls the list
        h.widget_mut().selected = 29;
        let rows = text(&h.render(popup));
        assert!(rows.iter().any(|r| r.contains("palette-29")) && !rows.iter().any(|r| r.contains("palette-0 ")));
        h.assert_popup_any_size();
        h.widget_mut().tab = 1;
        h.widget_mut().selected = 0;
        let rows = text(&h.render(popup));
        assert!(rows.iter().any(|r| r.contains("now  fire")) && rows.iter().any(|r| r.contains("Screenshot from 12-30.png")), "{rows:?}");
        h.assert_popup_any_size();
    }
}
