#!/usr/bin/env -S rashell widget run
//! The control center: quick settings, sliders and tabs for media, audio,
//! the system, network, bluetooth, weather, calendar, notifications and
//! power. Click the bar button (or `rashell popup control`) to open it, as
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
//! tabs = ["home", "media", "audio", "system", "network", "bluetooth", "weather", "calendar", "notifications", "power"]
//! city = ""              # weather: empty for the shell's `[location]`
//! latitude = 0.0
//! longitude = 0.0
//! units = "celsius"
//! calendars = []          # .ics files or directories of them
//! khal = false            # also read events with `khal list`
//! hotspot_ssid = "rashell"
//! hotspot_password = ""   # 8 characters or more to offer the hotspot
//! ```

use std::collections::VecDeque;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use chrono::{Datelike, Local, NaiveDate, NaiveDateTime, NaiveTime};
use rashell_widget::api::audio::{Audio, AudioAction, Direction, Target};
use rashell_widget::api::bluetooth::{Bluetooth, BluetoothAction};
use rashell_widget::api::media::{Control as MediaControl, Media, MediaAction};
use rashell_widget::api::network::{Enterprise, HotspotConfig, Network, NetworkAction};
use rashell_widget::api::notifications::{NotificationAction, Notifications};
use rashell_widget::api::{Brightness, BrightnessAction, BluetoothScan, NetworkScan, Power, PowerAction, Session, Shell, ShellAction};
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
    calendars: Vec<String>,
    khal: bool,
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
            calendars: Vec::new(),
            khal: false,
            hotspot_ssid: "rashell".into(),
            hotspot_password: String::new(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Tab {
    Home,
    Media,
    Audio,
    System,
    Network,
    Bluetooth,
    Weather,
    Calendar,
    Notifications,
    Power,
}

const TABS: [Tab; 10] = [Tab::Home, Tab::Media, Tab::Audio, Tab::System, Tab::Network, Tab::Bluetooth, Tab::Weather, Tab::Calendar, Tab::Notifications, Tab::Power];

impl Tab {
    fn name(self) -> &'static str {
        match self {
            Tab::Home => "home",
            Tab::Media => "media",
            Tab::Audio => "audio",
            Tab::System => "system",
            Tab::Network => "network",
            Tab::Bluetooth => "bluetooth",
            Tab::Weather => "weather",
            Tab::Calendar => "calendar",
            Tab::Notifications => "notifications",
            Tab::Power => "power",
        }
    }

    fn icon(self, theme: &Theme) -> &'static str {
        let i = theme.icons();
        match self {
            Tab::Home => i.home,
            Tab::Media => i.music,
            Tab::Audio => i.volume,
            Tab::System => i.chart,
            Tab::Network => i.wifi,
            Tab::Bluetooth => i.bluetooth,
            Tab::Weather => i.sun,
            Tab::Calendar => i.calendar,
            Tab::Notifications => i.bell,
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
const NOTE: u64 = 14;
const NOTE_DISMISS: u64 = 15;
const NOTE_CLEAR: u64 = 16;
const DND_FOR: u64 = 17;
const PROFILE: u64 = 18;
const SESSION: u64 = 19;
const CAL: u64 = 20;
const MUTE: u64 = 21;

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

/// Unfolded `KEY;params:value` lines of an iCalendar file.
fn ics_lines(text: &str) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    for raw in text.lines() {
        let raw = raw.trim_end_matches('\r');
        match (raw.strip_prefix(' ').or_else(|| raw.strip_prefix('\t')), lines.last_mut()) {
            (Some(rest), Some(last)) => last.push_str(rest),
            _ => lines.push(raw.to_string()),
        }
    }
    lines
}

/// An iCalendar date or date-time: (start, all day).
fn ics_date(value: &str) -> Option<(NaiveDateTime, bool)> {
    let value = value.trim();
    if value.len() == 8 {
        let date = NaiveDate::parse_from_str(value, "%Y%m%d").ok()?;
        return Some((date.and_time(NaiveTime::MIN), true));
    }
    let utc = value.ends_with('Z');
    let time = NaiveDateTime::parse_from_str(value.trim_end_matches('Z'), "%Y%m%dT%H%M%S").ok()?;
    let time = if utc { chrono::DateTime::<chrono::Utc>::from_naive_utc_and_offset(time, chrono::Utc).with_timezone(&Local).naive_local() } else { time };
    Some((time, false))
}

/// An event while it is read: (start and whether all day, summary, RRULE).
type Draft = (Option<(NaiveDateTime, bool)>, String, String);

/// Events of an iCalendar file between `from` and `to`, yearly, monthly,
/// weekly and daily repetitions expanded.
fn parse_ics(text: &str, from: NaiveDate, to: NaiveDate) -> Vec<CalEvent> {
    let mut events = Vec::new();
    // the event being read: start, summary, repetition rule
    let mut current: Option<Draft> = None;
    for line in ics_lines(text) {
        let (head, value) = line.split_once(':').unwrap_or((&line, ""));
        let key = head.split(';').next().unwrap_or(head);
        match (key, &mut current) {
            ("BEGIN", _) if value == "VEVENT" => current = Some((None, String::new(), String::new())),
            ("DTSTART", Some(event)) => event.0 = ics_date(value),
            ("SUMMARY", Some(event)) => event.1 = value.replace("\\,", ",").replace("\\;", ";").replace("\\n", " "),
            ("RRULE", Some(event)) => event.2 = value.to_string(),
            ("END", Some(_)) if value == "VEVENT" => {
                let Some((Some((start, all_day)), summary, rule)) = current.take() else { continue };
                for start in occurrences(start, &rule, from, to) {
                    events.push(CalEvent { start, all_day, summary: summary.clone() });
                }
            }
            _ => {}
        }
    }
    events
}

/// The starts of an event within `from..=to`.
fn occurrences(start: NaiveDateTime, rule: &str, from: NaiveDate, to: NaiveDate) -> Vec<NaiveDateTime> {
    let part = |name: &str| rule.split(';').find_map(|p| p.strip_prefix(name)?.strip_prefix('='));
    let interval: i64 = part("INTERVAL").and_then(|i| i.parse().ok()).unwrap_or(1).max(1);
    let until = part("UNTIL").and_then(ics_date).map(|(d, _)| d.date());
    let count: Option<usize> = part("COUNT").and_then(|c| c.parse().ok());
    let in_range = |d: NaiveDateTime| d.date() >= from && d.date() <= to;
    let Some(freq) = part("FREQ") else { return if in_range(start) { vec![start] } else { Vec::new() } };
    let mut out = Vec::new();
    for n in 0..2000i64 {
        if count.is_some_and(|c| n as usize >= c) {
            break;
        }
        let step = n * interval;
        let next = match freq {
            "DAILY" => Some(start + chrono::Duration::days(step)),
            "WEEKLY" => Some(start + chrono::Duration::weeks(step)),
            "MONTHLY" => start.checked_add_months(chrono::Months::new(step as u32)),
            "YEARLY" => start.checked_add_months(chrono::Months::new(12 * step as u32)),
            _ => None,
        };
        let Some(next) = next else { break };
        if next.date() > to || until.is_some_and(|u| next.date() > u) {
            break;
        }
        if in_range(next) {
            out.push(next);
        }
    }
    out
}

/// Events from `khal list`, one `date|time|title` per line.
fn parse_khal(text: &str) -> Vec<CalEvent> {
    text.lines()
        .filter_map(|line| {
            let mut parts = line.splitn(3, '|');
            let (date, time, title) = (parts.next()?.trim(), parts.next()?.trim(), parts.next()?.trim());
            let date = ["%Y-%m-%d", "%d.%m.%Y", "%m/%d/%Y", "%d/%m/%Y"].iter().find_map(|f| NaiveDate::parse_from_str(date, f).ok())?;
            let parsed = ["%H:%M", "%I:%M %p"].iter().find_map(|f| NaiveTime::parse_from_str(time, f).ok());
            Some(CalEvent { start: date.and_time(parsed.unwrap_or(NaiveTime::MIN)), all_day: parsed.is_none(), summary: title.to_string() })
        })
        .collect()
}

/// Events of the configured calendars in the coming weeks (blocking).
fn load_events(params: &Params) -> Vec<CalEvent> {
    let today = Local::now().date_naive();
    let (from, to) = (today - chrono::Duration::days(40), today + chrono::Duration::days(90));
    let home = PathBuf::from(std::env::var_os("HOME").unwrap_or_default());
    let mut files = Vec::new();
    for entry in &params.calendars {
        let path = entry.strip_prefix("~/").map_or_else(|| PathBuf::from(entry), |rest| home.join(rest));
        if path.is_dir() {
            // vdirsyncer style: a directory of .ics files, one level of calendars below
            let mut stack = vec![(path, 0)];
            while let Some((dir, depth)) = stack.pop() {
                for e in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
                    let p = e.path();
                    if p.is_dir() && depth < 2 {
                        stack.push((p, depth + 1));
                    } else if p.extension().is_some_and(|x| x == "ics") {
                        files.push(p);
                    }
                }
            }
        } else {
            files.push(path);
        }
    }
    let mut events: Vec<CalEvent> = files.iter().filter_map(|f| std::fs::read_to_string(f).ok()).flat_map(|t| parse_ics(&t, from, to)).collect();
    if params.khal {
        let out = std::process::Command::new("khal").args(["list", "--format", "{start-date}|{start-time}|{title}", "--day-format", "", "today", "60d"]).output();
        if let Ok(out) = out {
            events.extend(parse_khal(&String::from_utf8_lossy(&out.stdout)));
        }
    }
    events.sort();
    events.dedup();
    events
}

fn days_in_month(year: i32, month: u32) -> u32 {
    let (ny, nm) = if month == 12 { (year + 1, 1) } else { (year, month + 1) };
    NaiveDate::from_ymd_opt(ny, nm, 1).and_then(|d| d.pred_opt()).map(|d| d.day()).unwrap_or(30)
}

// ---- system stats ----

#[derive(Default)]
struct System {
    cpu: VecDeque<f32>,
    mem: VecDeque<f32>,
    last_cpu: Option<(u64, u64)>,
    mem_used: (u64, u64),
    load: String,
    uptime: u64,
    kernel: String,
    disk: Option<(u64, u64)>,
    sampled: Option<Instant>,
}

const HISTORY: usize = 120;

impl System {
    fn sample(&mut self) {
        let read = |p: &str| std::fs::read_to_string(p).unwrap_or_default();
        if let Some(line) = read("/proc/stat").lines().next() {
            let v: Vec<u64> = line.split_whitespace().skip(1).filter_map(|n| n.parse().ok()).collect();
            let (idle, total) = (v.get(3).copied().unwrap_or(0) + v.get(4).copied().unwrap_or(0), v.iter().sum::<u64>());
            if let Some((last_idle, last_total)) = self.last_cpu {
                let (di, dt) = (idle.saturating_sub(last_idle), total.saturating_sub(last_total));
                if dt > 0 {
                    push(&mut self.cpu, 1.0 - di as f32 / dt as f32);
                }
            }
            self.last_cpu = Some((idle, total));
        }
        let meminfo = read("/proc/meminfo");
        let field = |name: &str| meminfo.lines().find(|l| l.starts_with(name)).and_then(|l| l.split_whitespace().nth(1)?.parse::<u64>().ok()).unwrap_or(0);
        let (total, available) = (field("MemTotal:"), field("MemAvailable:"));
        self.mem_used = (total.saturating_sub(available), total);
        if total > 0 {
            push(&mut self.mem, self.mem_used.0 as f32 / total as f32);
        }
        self.load = read("/proc/loadavg").split_whitespace().take(3).collect::<Vec<_>>().join(" ");
        self.uptime = read("/proc/uptime").split('.').next().and_then(|s| s.parse().ok()).unwrap_or(0);
        if self.kernel.is_empty() {
            self.kernel = read("/proc/sys/kernel/osrelease").trim().to_string();
        }
        // the disk changes slowly
        if self.sampled.is_none_or(|t| t.elapsed() > Duration::from_secs(30)) {
            self.sampled = Some(Instant::now());
            self.disk = std::process::Command::new("df").args(["-Pk", "/"]).output().ok().and_then(|o| {
                let text = String::from_utf8_lossy(&o.stdout).into_owned();
                let line = text.lines().nth(1)?.to_string();
                let v: Vec<u64> = line.split_whitespace().skip(1).take(2).filter_map(|n| n.parse().ok()).collect();
                Some((*v.get(1)?, *v.first()?))
            });
        }
    }
}

fn push(history: &mut VecDeque<f32>, value: f32) {
    history.push_back(value.clamp(0.0, 1.0));
    while history.len() > HISTORY {
        history.pop_front();
    }
}

/// A sparkline of the last `width` values.
fn sparkline(values: &VecDeque<f32>, width: usize) -> String {
    const BLOCKS: [char; 8] = ['▁', '▂', '▃', '▄', '▅', '▆', '▇', '█'];
    let skip = values.len().saturating_sub(width);
    let line: String = values.iter().skip(skip).map(|v| BLOCKS[((v * 7.0).round() as usize).min(7)]).collect();
    format!("{}{line}", " ".repeat(width.saturating_sub(line.chars().count())))
}

fn kib(kib: u64) -> String {
    let gib = kib as f64 / 1024.0 / 1024.0;
    if gib >= 1.0 { format!("{gib:.1}G") } else { format!("{:.0}M", kib as f64 / 1024.0) }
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
    Events(Vec<CalEvent>),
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
    events: Vec<CalEvent>,
    events_at: Option<Instant>,
    month: (i32, u32),
    system: System,
    prompt: Option<Prompt>,
    /// A session button waiting for a second click.
    armed: Option<usize>,
    scanning: (bool, bool),
}

impl ControlCenter {
    fn tabs(&self) -> Vec<Tab> {
        let tabs: Vec<Tab> = self.params.tabs.iter().filter_map(|n| TABS.iter().copied().find(|t| t.name() == n)).collect();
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
        if stale(self.events_at, 300) && (!self.params.calendars.is_empty() || self.params.khal) {
            self.events_at = Some(Instant::now());
            let (params, sender) = (self.params.clone(), ctx.sender());
            std::thread::spawn(move || sender.send(Message::Events(load_events(&params))));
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
            Tab::Notifications => ctx.state::<Notifications>().map_or(0, |n| n.history.len()),
            Tab::Audio => ctx.state::<Audio>().map_or(0, |a| a.sinks.len() + a.sources.len()),
            _ => 0,
        }
    }

    /// Enter on the selection of a list.
    fn choose(&mut self, ctx: &mut Ctx<Self>) {
        let kind = match self.current() {
            Tab::Network => AP,
            Tab::Bluetooth => BT,
            Tab::Notifications => NOTE,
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
            NOTE | NOTE_DISMISS => {
                let Some(note) = ctx.state::<Notifications>().and_then(|n| n.history.get(index)).cloned() else { return };
                if kind == NOTE && button == Button::Left && note.actions.iter().any(|(k, _)| k == "default") {
                    ctx.act_or_log(NotificationAction::Invoke(note.id, "default".into()));
                } else {
                    ctx.act_or_log(NotificationAction::Dismiss(note.id));
                }
            }
            NOTE_CLEAR => ctx.act_or_log(NotificationAction::Clear),
            DND_FOR if index == 0 => ctx.act_or_log(NotificationAction::DndFor(60)),
            DND_FOR => ctx.act_or_log(NotificationAction::DndUntil { hour: 7, minute: 0 }),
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
            CAL => match index {
                0 => self.shift_month(-1),
                1 => self.shift_month(1),
                _ => self.month_today(),
            },
            _ => {}
        }
    }

    fn shift_month(&mut self, months: i32) {
        let index = self.month.0 * 12 + self.month.1 as i32 - 1 + months;
        self.month = (index.div_euclid(12), index.rem_euclid(12) as u32 + 1);
    }

    fn month_today(&mut self) {
        let today = Local::now().date_naive();
        self.month = (today.year(), today.month());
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

    fn draw_media(&self, ctx: &Ctx<Self>, buf: &mut Buffer, ui: &mut Ui) {
        let theme = *ui.theme();
        let area = buf.area;
        let Some(media) = ctx.state::<Media>() else { return };
        let Some(player) = media.players.iter().find(|p| Some(&p.id) == media.current.as_ref()).or(media.players.first()) else {
            heading(buf, 3, "nothing plays", &theme);
            return;
        };
        let w = area.width as usize;
        let mut y = 3;
        for (text, style) in [
            (player.title.clone(), theme.text().add_modifier(Modifier::BOLD)),
            (player.artist.clone(), theme.text()),
            (player.album.clone(), theme.dimmed()),
            (format!("{} · {}", player.identity, player.status.to_lowercase()), theme.dimmed()),
        ] {
            if y < area.height {
                buf.set_stringn(1, y, ellipsize(&text, w.saturating_sub(2)), w, style);
            }
            y += 1;
        }
        y += 1;
        if let (Some(position), Some(length)) = (player.position, player.length.filter(|l| *l > 0))
            && y < area.height
        {
            let bar_w = area.width.saturating_sub(16);
            let filled = (position as f64 / length as f64 * f64::from(bar_w)).round() as u16;
            let time = |us: u64| format!("{}:{:02}", us / 60_000_000, us / 1_000_000 % 60);
            buf.set_stringn(1, y, time(position), 6, theme.dimmed());
            for x in 0..bar_w {
                buf.set_string(8 + x, y, if x < filled { "━" } else { "─" }, Style::new().fg(if x < filled { theme.accent } else { theme.border }));
            }
            buf.set_stringn(9 + bar_w, y, time(length), 6, theme.dimmed());
            y += 2;
        }
        let icons = theme.icons();
        let mut x = area.width.saturating_sub(15) / 2;
        for (i, glyph) in [icons.prev, if player.status == "Playing" { icons.pause } else { icons.play }, icons.next].iter().enumerate() {
            x += ui.button(buf, x, y, &format!(" {glyph} "), id(MEDIA, i), false);
        }
        if media.players.len() > 1 && y + 2 < area.height {
            buf.set_stringn(1, y + 2, format!("{} players: the bar's player widget cycles them", media.players.len()), w, theme.dimmed());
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

    fn draw_system(&self, buf: &mut Buffer, ui: &mut Ui) {
        let theme = *ui.theme();
        let area = buf.area;
        let s = &self.system;
        let graph_w = area.width.saturating_sub(14) as usize;
        let mut y = 3;
        let cpu = s.cpu.back().copied().unwrap_or(0.0);
        let mem = s.mem.back().copied().unwrap_or(0.0);
        for (label, value, history, color) in [("cpu", cpu, &s.cpu, theme.yellow), ("mem", mem, &s.mem, theme.blue)] {
            if y + 1 >= area.height {
                break;
            }
            buf.set_stringn(1, y, format!("{label} {:>4.0}%", value * 100.0), 10, theme.text());
            buf.set_stringn(12, y, sparkline(history, graph_w), graph_w, Style::new().fg(color));
            y += 2;
        }
        let rows = [
            ("memory", format!("{} / {}", kib(s.mem_used.0), kib(s.mem_used.1))),
            ("disk /", s.disk.map(|(u, t)| format!("{} / {} ({:.0}%)", kib(u), kib(t), u as f64 / t.max(1) as f64 * 100.0)).unwrap_or_else(|| "?".into())),
            ("load", s.load.clone()),
            ("uptime", duration(s.uptime)),
            ("kernel", s.kernel.clone()),
        ];
        for (label, value) in rows {
            if y >= area.height {
                break;
            }
            buf.set_line(1, y, &Line::from(vec![ui.dim(format!("{label:<8}")), ui.text(value)]), area.width.saturating_sub(1));
            y += 1;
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
            let lock = if ap.enterprise { " 802.1X" } else if ap.secure { " 🔒" } else { "" };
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

    fn draw_calendar(&self, buf: &mut Buffer, ui: &mut Ui) {
        let theme = *ui.theme();
        let area = buf.area;
        let Some(first) = NaiveDate::from_ymd_opt(self.month.0, self.month.1, 1) else { return };
        let today = Local::now().date_naive();
        let header = first.format("%B %Y").to_string();
        if area.height > 2 {
            ui.button(buf, 1, 2, "<", id(CAL, 0), false);
            buf.set_stringn(5, 2, &header, area.width as usize, theme.text().add_modifier(Modifier::BOLD));
            ui.button(buf, 6 + header.chars().count() as u16, 2, ">", id(CAL, 1), false);
            ui.button(buf, 10 + header.chars().count() as u16, 2, "today", id(CAL, 2), false);
        }
        for (i, day) in ["Mo", "Tu", "We", "Th", "Fr", "Sa", "Su"].iter().enumerate() {
            if area.height > 4 {
                buf.set_stringn(1 + i as u16 * 3, 4, day, area.width.saturating_sub(1 + i as u16 * 3) as usize, Style::new().fg(if i >= 5 { theme.dim } else { theme.accent }));
            }
        }
        let offset = first.weekday().num_days_from_monday();
        let in_month: Vec<&CalEvent> = self.events.iter().filter(|e| e.start.year() == self.month.0 && e.start.month() == self.month.1).collect();
        for day in 1..=days_in_month(self.month.0, self.month.1) {
            let cell = offset + day - 1;
            let (x, y) = (1 + (cell % 7) as u16 * 3, 5 + (cell / 7) as u16);
            if y >= area.height || x + 2 > area.width {
                continue;
            }
            let date = NaiveDate::from_ymd_opt(self.month.0, self.month.1, day);
            let busy = in_month.iter().any(|e| Some(e.start.date()) == date);
            let style = if date == Some(today) {
                theme.highlight()
            } else if busy {
                Style::new().fg(theme.yellow).add_modifier(Modifier::BOLD)
            } else if cell % 7 >= 5 {
                theme.dimmed()
            } else {
                theme.text()
            };
            buf.set_stringn(x, y, format!("{day:>2}"), 2, style);
        }
        // events of the month beside the grid, or below it when narrow
        let (ex, mut ey) = if area.width >= 50 { (24u16, 4u16) } else { (1, 12) };
        let list: Vec<&CalEvent> = if in_month.is_empty() { self.upcoming().take(10).collect() } else { in_month };
        if list.is_empty() && ey < area.height {
            let hint = if self.params.calendars.is_empty() && !self.params.khal { "no calendars: set `calendars` or `khal`" } else { "no events" };
            buf.set_stringn(ex, ey, hint, area.width.saturating_sub(ex) as usize, theme.dimmed());
        }
        for event in list {
            if ey >= area.height {
                break;
            }
            let when = if event.all_day { event.start.format("%a %d").to_string() } else { event.start.format("%a %d %H:%M").to_string() };
            let past = event.start.date() < today;
            let line = Line::from(vec![ui.dim(format!("{when}  ")), Span::styled(event.summary.clone(), if past { theme.dimmed() } else { theme.text() })]);
            buf.set_line(ex, ey, &line, area.width.saturating_sub(ex));
            ey += 1;
        }
    }

    fn draw_notifications(&self, ctx: &Ctx<Self>, buf: &mut Buffer, ui: &mut Ui) {
        let theme = *ui.theme();
        let area = buf.area;
        let Some(notes) = ctx.state::<Notifications>() else { return };
        let mut x = 1;
        x += ui.button(buf, x, 2, if notes.dnd { "silent" } else { "not silent" }, id(TOGGLE, 2), notes.dnd) + 1;
        x += ui.button(buf, x, 2, "1 hour", id(DND_FOR, 0), false) + 1;
        x += ui.button(buf, x, 2, "until morning", id(DND_FOR, 1), false) + 1;
        if !notes.history.is_empty() {
            ui.button(buf, x.max(area.width.saturating_sub(12)), 2, "clear all", id(NOTE_CLEAR, 0), false);
        }
        let mut y = 4;
        for (i, note) in notes.history.iter().enumerate() {
            if y + 1 >= area.height {
                break;
            }
            let color = if note.urgency >= 2 { theme.red } else { theme.accent };
            let line = Line::from(vec![Span::styled(format!(" {}  ", note.app), Style::new().fg(color)), ui.text(ellipsize(&note.summary, (area.width as usize).saturating_sub(note.app.chars().count() + 8)))]);
            ui.row(buf, Rect::new(0, y, area.width.saturating_sub(4), 1), line, id(NOTE, i), i == self.selected);
            ui.button(buf, area.width.saturating_sub(3), y, "x", id(NOTE_DISMISS, i), false);
            let body = note.body.split_whitespace().collect::<Vec<_>>().join(" ");
            buf.set_stringn(3, y + 1, ellipsize(&body, area.width.saturating_sub(4) as usize), area.width as usize, theme.dimmed());
            y += 2;
        }
        if notes.history.is_empty() && y < area.height {
            buf.set_stringn(1, y, "no notifications", area.width as usize, theme.dimmed());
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
        ctx.every(Duration::from_secs(1));
        let mut widget = ControlCenter {
            params: ctx.params().unwrap_or_default(),
            tab: 0,
            selected: 0,
            bars: Vec::new(),
            weather: None,
            weather_at: None,
            events: Vec::new(),
            events_at: None,
            month: (2000, 1),
            system: System::default(),
            prompt: None,
            armed: None,
            scanning: (false, false),
        };
        widget.month_today();
        widget
    }

    fn update(&mut self, ctx: &mut Ctx<Self>, event: Event<Message>) -> Redraw {
        let popup = |ctx: &Ctx<Self>, s: SurfaceId| ctx.surface(s).is_some_and(SurfaceInfo::is_popup);
        match event {
            Event::Message(Message::Weather(report)) => {
                self.weather = Some(report);
                Redraw::Yes
            }
            Event::Message(Message::Events(events)) => {
                self.events = events;
                Redraw::Yes
            }
            Event::Timer(_) => {
                if !self.open(ctx) {
                    return Redraw::No;
                }
                self.system.sample();
                Redraw::Yes
            }
            Event::State(_) | Event::Theme => Redraw::Yes,
            Event::Params => {
                self.params = ctx.params().unwrap_or_default();
                self.weather_at = None;
                self.events_at = None;
                Redraw::Yes
            }
            Event::SurfaceOpened(s) if popup(ctx, s) => {
                self.refresh(ctx);
                self.system.sample();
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
                    Some((CAL, _)) => self.shift_month(steps.signum()),
                    _ if self.current() == Tab::Calendar => self.shift_month(steps.signum()),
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
                    KeyCode::Left | KeyCode::Char('h') if self.current() == Tab::Calendar => self.shift_month(-1),
                    KeyCode::Right | KeyCode::Char('l') if self.current() == Tab::Calendar => self.shift_month(1),
                    KeyCode::Enter => self.choose(ctx),
                    KeyCode::Char('p') if self.current() == Tab::Bluetooth => self.click(ctx, id(BT_PAIR, self.selected), Button::Left, Position::default()),
                    KeyCode::Char('t') if self.current() == Tab::Bluetooth => self.click(ctx, id(BT_TRUST, self.selected), Button::Left, Position::default()),
                    KeyCode::Char('x') | KeyCode::Delete if self.current() == Tab::Bluetooth => {
                        self.click(ctx, id(BT_FORGET, self.selected), Button::Left, Position::default())
                    }
                    KeyCode::Char('x') | KeyCode::Delete if self.current() == Tab::Notifications => {
                        self.click(ctx, id(NOTE_DISMISS, self.selected), Button::Left, Position::default())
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
            Tab::Media => self.draw_media(ctx, buf, ui),
            Tab::Audio => self.draw_audio(ctx, buf, ui),
            Tab::System => self.draw_system(buf, ui),
            Tab::Network => self.draw_network(ctx, buf, ui),
            Tab::Bluetooth => self.draw_bluetooth(ctx, buf, ui),
            Tab::Weather => self.draw_weather(buf, ui),
            Tab::Calendar => self.draw_calendar(buf, ui),
            Tab::Notifications => self.draw_notifications(ctx, buf, ui),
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

    const ICS: &str = "BEGIN:VCALENDAR\r\nBEGIN:VEVENT\r\nDTSTART;VALUE=DATE:20261224\r\nSUMMARY:Christmas\r\n eve\r\nRRULE:FREQ=YEARLY\r\nEND:VEVENT\r\nBEGIN:VEVENT\r\nDTSTART:20261210T143000\r\nSUMMARY:Dentist\\, again\r\nEND:VEVENT\r\nBEGIN:VEVENT\r\nDTSTART:20261201T090000\r\nRRULE:FREQ=WEEKLY;COUNT=3\r\nSUMMARY:Standup\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n";

    #[test]
    fn reads_calendars() {
        let (from, to) = (NaiveDate::from_ymd_opt(2026, 12, 1).unwrap(), NaiveDate::from_ymd_opt(2027, 12, 31).unwrap());
        let mut events = parse_ics(ICS, from, to);
        events.sort();
        let names: Vec<(String, &str)> = events.iter().map(|e| (e.start.format("%Y-%m-%d %H:%M").to_string(), e.summary.as_str())).collect();
        assert_eq!(
            names,
            [
                ("2026-12-01 09:00".to_string(), "Standup"),
                ("2026-12-08 09:00".into(), "Standup"),
                ("2026-12-10 14:30".into(), "Dentist, again"),
                ("2026-12-15 09:00".into(), "Standup"),
                ("2026-12-24 00:00".into(), "Christmaseve"),
                ("2027-12-24 00:00".into(), "Christmaseve"),
            ]
        );
        assert!(events[4].all_day && !events[2].all_day);
        let khal = parse_khal("2026-12-11|10:00|Lunch\n12.12.2026||Party\nnot an event\n");
        assert_eq!(khal.len(), 2);
        assert!(khal[1].all_day);
    }

    #[test]
    fn hit_ids_round_trip() {
        assert_eq!(split_id(id(BT_TRUST, 7)), (BT_TRUST, 7));
        assert_eq!(sparkline(&VecDeque::from([0.0, 1.0]), 4), "  ▁█");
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
        assert!(rows[0].contains("home") && rows[0].contains(theme_icons().music), "{}", rows[0]);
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
            h.widget_mut().events = parse_ics(ICS, NaiveDate::from_ymd_opt(2026, 1, 1).unwrap(), NaiveDate::from_ymd_opt(2030, 1, 1).unwrap());
            h.widget_mut().weather = Some(Err("offline".into()));
            h.assert_any_size().assert_popup_any_size();
        }
    }
}
