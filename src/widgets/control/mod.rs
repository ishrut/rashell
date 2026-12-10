//! The control center: quick settings, sliders and tabs for audio, a
//! neofetch-style summary of the system, the theme (palette and dark or
//! light), the wallpaper, network, bluetooth, weather and power. Click the bar button (or `rashell popup control`) to open it, as
//! a popup or, with `sidebar`, a full-height side panel.
//!
//! In the panel: Tab / Shift+Tab or the number keys switch tabs, arrows and
//! Enter pick in lists, the wheel changes sliders.

use std::time::{Duration, Instant};

use chrono::{Local, NaiveDate, NaiveDateTime};
use crate::widgets::kit::api::audio::{Audio, AudioAction, Direction, Target};
use crate::widgets::kit::api::bluetooth::{Bluetooth, BluetoothAction};
use crate::widgets::kit::api::media::{Control as MediaControl, Media, MediaAction};
use crate::widgets::kit::api::network::{Enterprise, HotspotConfig, Network, NetworkAction};
use crate::widgets::kit::api::notifications::{NotificationAction, Notifications};
use crate::widgets::kit::api::{Brightness, BrightnessAction, BluetoothScan, Calendar, Compositor, NetworkScan, Outputs, Power, PowerAction, Session, Shell, ShellAction, ThemeChoice};
use crate::widgets::kit::prelude::*;
use crate::widgets::kit::ui::ellipsize;
use crate::widgets::kit::weather::{Location, Report, describe};
use crate::widgets::kit::Side;

use crate::widgets::Meta;

mod audio;
mod bluetooth;
mod fetch;
mod home;
mod network;
mod power;
mod theme;
mod wallpaper;
mod weather;

use fetch::Fetch;

/// The widget's name, surfaces and params defaults.
pub const META: Meta = Meta {
    name: "control",
    surfaces: &["bar", "popup"],
    launcher: None,
    params: r#"
sidebar = ""            # "left" or "right": a side panel instead of a popup
width = 62
height = 30
tabs = ["home", "audio", "fetch", "theme", "wallpaper", "network", "bluetooth", "weather", "power"]
city = ""              # weather: empty for the shell's `[location]`
latitude = 0.0
longitude = 0.0
units = "celsius"
hotspot_ssid = "rashell"
hotspot_password = ""   # 8 characters or more to offer the hotspot
"#,
};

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

pub enum Message {
    Weather(Result<Report, String>),
}

pub struct ControlCenter {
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
    /// The first row the tab's list shows: the wheel moves it.
    scroll: usize,
    /// Rows the list showed in the last render, to keep the keyboard's
    /// selection in view and stop the wheel at the end.
    rows_shown: std::cell::Cell<usize>,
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
            std::thread::spawn(move || sender.send(Message::Weather(crate::widgets::kit::weather::fetch(&location))));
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

    /// The first row to show of a list of `len` in `rows`: the wheel's
    /// offset, kept in range. Drawing calls it, which remembers `rows`.
    fn first_row(&self, len: usize, rows: usize) -> usize {
        self.rows_shown.set(rows);
        self.scroll.min(len.saturating_sub(rows))
    }

    /// Scrolls so the keyboard's selection is in view.
    fn follow_selection(&mut self) {
        let rows = self.rows_shown.get().max(1);
        if self.selected < self.scroll {
            self.scroll = self.selected;
        } else if self.selected >= self.scroll + rows {
            self.scroll = self.selected + 1 - rows;
        }
    }

    /// The selection from the row under the pointer: hovering selects.
    fn hover(&mut self, ctx: &Ctx<Self>, hit: u64) {
        let (kind, index) = split_id(hit);
        let row = match kind {
            AP => ctx.state::<Network>().and_then(|n| network::ap_order(n).iter().position(|i| *i == index)),
            BT | PALETTE | WALLPAPER | SINK => Some(index),
            SOURCE => Some(ctx.state::<Audio>().map_or(0, |a| a.sinks.len()) + index),
            _ => None,
        };
        if let Some(row) = row {
            self.selected = row;
        }
    }

    fn switch(&mut self, ctx: &mut Ctx<Self>, tab: usize) {
        self.tab = tab.min(self.tabs().len() - 1);
        self.selected = 0;
        self.scroll = 0;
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
        let index = match kind {
            SOURCE => self.selected - ctx.state::<Audio>().map_or(0, |a| a.sinks.len()),
            // the network list is sorted: its rows aren't the access points' order
            AP => match ctx.state::<Network>().and_then(|n| network::ap_order(n).get(self.selected).copied()) {
                Some(index) => index,
                None => return,
            },
            _ => self.selected,
        };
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
        // icons only, each in the same slot: room on the right for icons a
        // font draws wider than a cell, so they never run into the next
        const SLOT: u16 = 4;
        let mut x = 0;
        for (i, tab) in tabs.iter().enumerate() {
            let rect = Rect::new(x, 0, SLOT, 1).intersection(buf.area);
            if rect.is_empty() {
                break;
            }
            let style = if i == self.tab { Style::new().fg(theme.bg).bg(theme.accent).add_modifier(Modifier::BOLD) } else if ui.hovered(rect) { theme.hover() } else { theme.dimmed() };
            buf.set_style(rect, style);
            buf.set_stringn(rect.x + 1, 0, tab.icon(&theme), rect.width.saturating_sub(1) as usize, style);
            ui.hit(rect, id(TAB, i));
            x += SLOT;
        }
        // the current tab's name, apart at the right end
        let name = tabs.get(self.tab).map(|t| t.name()).unwrap_or_default();
        let name_x = width.saturating_sub(name.chars().count() as u16 + 1);
        if name_x > x + 1 {
            buf.set_stringn(name_x, 0, name, (width - name_x) as usize, theme.dimmed());
        }
        if buf.area.height > 1 {
            buf.set_stringn(0, 1, "─".repeat(width as usize), width as usize, Style::new().fg(theme.border));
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
            scroll: 0,
            rows_shown: std::cell::Cell::new(1),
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
            Event::Hover { surface, hit: Some(hit), .. } if popup(ctx, surface) => {
                self.hover(ctx, hit);
                Redraw::No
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
                    // the wheel scrolls the list; the pointer keeps selecting
                    _ => {
                        let max = self.list_len(ctx).saturating_sub(self.rows_shown.get());
                        self.scroll = (self.scroll as i64 + i64::from(steps)).clamp(0, max as i64) as usize;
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
                    KeyCode::Up | KeyCode::Char('k') => {
                        self.selected = self.selected.saturating_sub(1);
                        self.follow_selection();
                    }
                    KeyCode::Down | KeyCode::Char('j') => {
                        self.selected = (self.selected + 1).min(len.saturating_sub(1));
                        self.follow_selection();
                    }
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::widgets::kit::api::StateUpdate;
    use crate::widgets::kit::testing::Harness;

    fn events() -> Vec<CalEvent> {
        let at = |y, m, d, h| NaiveDate::from_ymd_opt(y, m, d).unwrap().and_hms_opt(h, 0, 0).unwrap();
        vec![CalEvent { start: at(2026, 12, 10, 14), all_day: false, summary: "Dentist".into() }, CalEvent { start: at(2026, 12, 24, 0), all_day: true, summary: "Christmas".into() }]
    }

    #[test]
    fn hit_ids_round_trip() {
        assert_eq!(split_id(id(BT_TRUST, 7)), (BT_TRUST, 7));
        assert_eq!(duration(3 * 3600 + 120), "3h 02m");
    }

    fn theme_icons() -> &'static crate::widgets::kit::icons::Icons {
        Theme::default().icons()
    }

    #[test]
    fn home_tab_shows_toggles_and_sliders() {
        use crate::widgets::kit::api::audio::Device;
        use crate::widgets::kit::testing::text;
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
        use super::fetch::{bytes, logo, os_release};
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
        let shown = crate::widgets::kit::testing::text(&h.render(popup)).join("\n");
        if std::env::var_os("SHOW").is_some() {
            println!("{shown}");
        }
        assert!(shown.contains("me@box") && shown.contains("Kernel: Linux") && shown.contains("Memory:"), "{shown}");
    }

    #[test]
    fn theme_and_wallpaper_tabs() {
        use crate::widgets::kit::api::PaletteInfo;
        use crate::widgets::kit::testing::text;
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
        let buf = h.render(popup);
        let rows = text(&buf);
        if std::env::var_os("SHOW").is_some() {
            println!("{}", rows.join("\n"));
        }
        assert!(rows.iter().any(|r| r.contains(" light ") && r.contains("back to config")), "{rows:?}");
        // the mode in use is a chip filled with the accent
        let light = rows[2].find(" light ").unwrap() as u16 + 1;
        assert_eq!(buf[(light, 2)].bg, Theme::default().accent);
        assert!(rows.iter().any(|r| r.contains("●") && r.contains("palette-3")));
        // the wheel scrolls the list, the selection stays, a scrollbar shows
        use crate::widgets::kit::messages::Input;
        h.input(popup, Input::Scroll { x: 5, y: 10, steps: 40 });
        let rows = text(&h.render(popup));
        assert!(rows.iter().any(|r| r.contains("palette-29")) && !rows.iter().any(|r| r.contains("palette-0 ")), "{rows:?}");
        assert_eq!(h.widget().selected, 0);
        assert!(rows.iter().any(|r| r.ends_with('┃')), "a scrollbar: {rows:?}");
        // the pointer selects the row under it, the one row highlighted
        h.input(popup, Input::Hover(Some((5, 10))));
        let buf = h.render(popup);
        let under = text(&buf)[10].clone();
        let selected = h.widget().selected;
        assert!(under.contains(&format!("palette-{selected} ")), "{under:?} is palette {selected}");
        let highlighted = (0..buf.area.height).filter(|y| buf[(2, *y)].bg == Theme::default().surface).count();
        assert_eq!(highlighted, 1, "one highlighted row");
        h.assert_popup_any_size();
        h.widget_mut().tab = 1;
        h.widget_mut().selected = 0;
        let rows = text(&h.render(popup));
        assert!(rows.iter().any(|r| r.contains("now  fire")) && rows.iter().any(|r| r.contains("Screenshot from 12-30.png")), "{rows:?}");
        h.assert_popup_any_size();
    }
}
