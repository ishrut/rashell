//! Background services collecting the state shown by the bar and its popups.
//!
//! Each service runs in its own thread and writes into the shared [`Status`].
//! Actions (changing the volume, connecting a device, ...) run on short lived
//! threads and then [`Kick`] their service so the change shows up immediately.
//!
//! Every write to the status bumps a version and wakes whoever waits for a
//! change ([`Shared::wait_change`]): the widget host pushes new state to
//! widgets then, instead of polling.

pub mod audio;
pub mod bluetooth;
pub mod brightness;
pub mod calendar;
pub mod display;
pub mod clipboard;
pub mod mpris;
pub mod network;
pub mod notifications;
pub mod power;
pub mod spectrum;
pub mod tray;
pub mod watch;

use std::ops::{Deref, DerefMut};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use crate::compositor;

#[derive(Default)]
pub struct Status {
    pub compositor: compositor::State,
    pub audio: crate::widgets::kit::api::Audio,
    pub network: network::Network,
    pub bluetooth: bluetooth::Bluetooth,
    pub player: mpris::Players,
    pub clipboard: Vec<String>,
    pub notifications: notifications::Center,
    pub tray: crate::widgets::kit::api::Tray,
    pub power: crate::widgets::kit::api::Power,
    pub brightness: crate::widgets::kit::api::Brightness,
    pub calendar: crate::widgets::kit::api::Calendar,
    /// Spectrum levels while a visualizer asks, see [`Shared::spectrum_wanted`].
    pub spectrum: Vec<f32>,
    pub caffeine: bool,
    /// When caffeine ends (unix seconds), `None` while it holds until
    /// turned off.
    pub caffeine_until: Option<i64>,
    pub night_light: Option<u32>,
    /// `prefer-dark` in GNOME's `color-scheme`.
    pub dark: bool,
}

/// What widgets keep asking for while they show it: wifi scans, bluetooth
/// discovery, the spectrum. Kept apart from [`Status`] since asking is not
/// a change of state.
#[derive(Default)]
struct Wants {
    network_scan: Option<Instant>,
    bluetooth_scan: Option<Instant>,
    spectrum: Option<Instant>,
}

/// Something a widget asks for, see [`Shared::ask`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Want {
    NetworkScan,
    BluetoothScan,
    Spectrum,
}

static GLOBAL: std::sync::OnceLock<Shared> = std::sync::OnceLock::new();

/// The services' state, once they run in this process (for components
/// that aren't handed it, like wallpapers).
pub fn global() -> Option<Shared> {
    GLOBAL.get().cloned()
}

/// The services' state, shared with everything that shows it. Cheap to clone.
#[derive(Clone, Default)]
pub struct Shared(Arc<SharedInner>);

#[derive(Default)]
struct SharedInner {
    status: Mutex<Status>,
    /// Bumped by every write to `status`, with `changed` notified.
    version: Mutex<u64>,
    changed: Condvar,
    wants: Mutex<Wants>,
}

/// The status, locked. Writing through it counts as a change, announced
/// when it is dropped.
pub struct StatusGuard<'a> {
    guard: MutexGuard<'a, Status>,
    shared: &'a SharedInner,
    written: bool,
}

impl Deref for StatusGuard<'_> {
    type Target = Status;
    fn deref(&self) -> &Status {
        &self.guard
    }
}

impl DerefMut for StatusGuard<'_> {
    fn deref_mut(&mut self) -> &mut Status {
        self.written = true;
        &mut self.guard
    }
}

impl Drop for StatusGuard<'_> {
    fn drop(&mut self) {
        if self.written {
            self.shared.bump();
        }
    }
}

impl SharedInner {
    fn bump(&self) {
        *self.version.lock().unwrap_or_else(|e| e.into_inner()) += 1;
        self.changed.notify_all();
    }
}

/// How long something asked for stays wanted.
const WANTED: Duration = Duration::from_secs(2);

impl Shared {
    pub fn lock(&self) -> StatusGuard<'_> {
        // a panicking service thread must not take the bar down with it
        let guard = self.0.status.lock().unwrap_or_else(|e| e.into_inner());
        StatusGuard { guard, shared: &self.0, written: false }
    }

    /// The version of the status, bumped by every change.
    pub fn version(&self) -> u64 {
        *self.0.version.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Waits until the version differs from `seen`, at most `timeout`;
    /// returns the version then.
    pub fn wait_change(&self, seen: u64, timeout: Duration) -> u64 {
        let version = self.0.version.lock().unwrap_or_else(|e| e.into_inner());
        let (version, _) = self.0.changed.wait_timeout_while(version, timeout, |v| *v == seen).unwrap_or_else(|e| e.into_inner());
        *version
    }

    /// Announces a change made outside the status (dimming, a location).
    pub fn touch(&self) {
        self.0.bump();
    }

    /// Asks for `want` to go on for a while; widgets ask again as long as
    /// they show it.
    pub fn ask(&self, want: Want) {
        let mut wants = self.0.wants.lock().unwrap_or_else(|e| e.into_inner());
        let slot = match want {
            Want::NetworkScan => &mut wants.network_scan,
            Want::BluetoothScan => &mut wants.bluetooth_scan,
            Want::Spectrum => &mut wants.spectrum,
        };
        *slot = Some(Instant::now());
    }

    /// Whether `want` was asked for recently.
    pub fn wanted(&self, want: Want) -> bool {
        let wants = self.0.wants.lock().unwrap_or_else(|e| e.into_inner());
        let asked = match want {
            Want::NetworkScan => wants.network_scan,
            Want::BluetoothScan => wants.bluetooth_scan,
            Want::Spectrum => wants.spectrum,
        };
        asked.is_some_and(|t| t.elapsed() < WANTED)
    }
}

/// Wakes a service up before its polling interval elapsed.
#[derive(Clone, Default)]
pub struct Kick(Arc<AtomicBool>);

impl Kick {
    pub fn kick(&self) {
        self.0.store(true, Ordering::Relaxed);
    }

    /// Sleeps for `interval` or until kicked.
    pub fn wait(&self, interval: Duration) {
        let start = Instant::now();
        while start.elapsed() < interval {
            if self.0.swap(false, Ordering::Relaxed) {
                return;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }
}

/// Handles used to trigger service actions.
#[derive(Clone)]
pub struct Services {
    pub shared: Shared,
    pub audio: audio::Handle,
    pub display: display::Handle,
    pub network: Kick,
    pub bluetooth: Kick,
    pub player: Kick,
    pub notifications: Kick,
    pub tray: Kick,
    pub power: Kick,
    pub brightness: Kick,
    pub clipboard: clipboard::Clipboard,
}

impl Services {
    /// Starts the services, with the clipboard history size of the
    /// configuration on `bus`.
    pub fn start(bus: &crate::core::bus::Bus) -> Self {
        let history_size = bus.config().get().notifications.history_size;
        let shared = Shared::default();
        let _ = GLOBAL.set(shared.clone());
        let services = Self {
            audio: audio::start(shared.clone()),
            display: display::start(shared.clone()),
            network: Kick::default(),
            bluetooth: Kick::default(),
            player: Kick::default(),
            notifications: Kick::default(),
            tray: Kick::default(),
            power: Kick::default(),
            brightness: Kick::default(),
            clipboard: clipboard::Clipboard::start(shared.clone(), history_size.min(50)),
            shared,
        };

        services.shared.lock().dark = color_scheme_dark();
        // caffeine survives restarts, and ends on its own when timed
        if let Some(until) = load_caffeine() {
            let _ = services.set_caffeine(Some(until));
        }
        let caffeine = services.clone();
        spawn("caffeine", move || {
            loop {
                std::thread::sleep(Duration::from_secs(5));
                let expired = caffeine.shared.lock().caffeine_until.is_some_and(|t| t <= chrono::Local::now().timestamp());
                if expired {
                    let _ = caffeine.set_caffeine(None);
                }
            }
        });
        let (calendar_bus, shared) = (bus.clone(), services.shared.clone());
        spawn("calendar", move || calendar::run(&calendar_bus, shared));
        let shared = services.shared.clone();
        spawn("compositor", move || compositor::get().follow(&mut |state| shared.lock().compositor = state.clone()));
        let (shared, kick) = (services.shared.clone(), services.network.clone());
        watch::system_signals("network-signals", "org.freedesktop.NetworkManager", services.network.clone());
        spawn("network", move || network::run(shared, kick));
        let (shared, kick) = (services.shared.clone(), services.bluetooth.clone());
        spawn("bluetooth", move || bluetooth::run(shared, kick));
        let (shared, kick) = (services.shared.clone(), services.player.clone());
        spawn("mpris", move || mpris::run(shared, kick));
        let (shared, kick) = (services.shared.clone(), services.notifications.clone());
        spawn("notifications", move || notifications::run(shared, kick));
        let (shared, kick) = (services.shared.clone(), services.tray.clone());
        spawn("tray", move || tray::run(shared, kick));
        let shared = services.shared.clone();
        spawn("spectrum", move || spectrum::run(shared));
        let (shared, kick) = (services.shared.clone(), services.power.clone());
        watch::system_signals("upower-signals", "org.freedesktop.UPower", services.power.clone());
        watch::system_signals("profile-signals", "net.hadess.PowerProfiles", services.power.clone());
        spawn("power", move || power::run(shared, kick));
        let (shared, kick) = (services.shared.clone(), services.brightness.clone());
        watch::uevents("backlight-events", "backlight", services.brightness.clone());
        spawn("brightness", move || brightness::run(shared, kick));
        services
    }
}

fn caffeine_file() -> std::path::PathBuf {
    crate::core::config::state_dir().join("caffeine")
}

/// The caffeine saved by the last run: `Some(None)` until turned off,
/// `Some(Some(t))` until unix time `t`.
fn load_caffeine() -> Option<Option<i64>> {
    let text = std::fs::read_to_string(caffeine_file()).ok()?;
    match text.trim() {
        "on" => Some(None),
        t => t.parse::<i64>().ok().filter(|t| *t > chrono::Local::now().timestamp()).map(Some),
    }
}

impl Services {
    /// Caffeine on until a unix time (`Some(None)` until turned off), or
    /// off with `None`. Remembered across restarts.
    pub fn set_caffeine(&self, on: Option<Option<i64>>) -> Result<(), String> {
        self.display.send(display::Request::Caffeine(on.is_some()))?;
        self.shared.lock().caffeine_until = on.flatten();
        let file = caffeine_file();
        let _ = match on {
            None => std::fs::remove_file(&file),
            Some(None) => std::fs::write(&file, "on"),
            Some(Some(t)) => std::fs::write(&file, t.to_string()),
        };
        Ok(())
    }
}

/// Whether GNOME's `color-scheme` asks for dark themes.
pub fn color_scheme_dark() -> bool {
    crate::ui::output_of("gsettings", &["get", "org.gnome.desktop.interface", "color-scheme"]).is_some_and(|v| v.contains("dark"))
}

/// Asks applications for dark or light themes (GNOME's `color-scheme`,
/// which the settings portal passes on to GTK, Qt and browsers).
pub fn set_color_scheme(dark: bool) -> Result<(), String> {
    let value = if dark { "prefer-dark" } else { "default" };
    let status = std::process::Command::new("gsettings")
        .args(["set", "org.gnome.desktop.interface", "color-scheme", value])
        .status()
        .map_err(|e| format!("gsettings: {e}"))?;
    if status.success() { Ok(()) } else { Err("gsettings failed".into()) }
}

pub fn spawn(name: &str, f: impl FnOnce() + Send + 'static) {
    std::thread::Builder::new()
        .name(name.into())
        .spawn(f)
        .expect("failed to spawn a thread");
}

#[cfg(test)]
mod change_tests {
    use super::*;

    #[test]
    fn writes_announce_changes_reads_and_asks_do_not() {
        let shared = Shared::default();
        let start = shared.version();
        let _ = shared.lock().caffeine;
        shared.ask(Want::NetworkScan);
        assert_eq!(shared.version(), start, "reading and asking change nothing");
        assert!(shared.wanted(Want::NetworkScan) && !shared.wanted(Want::Spectrum));
        shared.lock().caffeine = true;
        assert_eq!(shared.version(), start + 1);
        // a waiter wakes at once, not at its timeout
        let waiter = shared.clone();
        let seen = shared.version();
        let woke = std::thread::spawn(move || {
            let begin = Instant::now();
            (waiter.wait_change(seen, Duration::from_secs(5)), begin.elapsed())
        });
        std::thread::sleep(Duration::from_millis(50));
        shared.lock().dark = true;
        let (version, waited) = woke.join().unwrap();
        assert_eq!(version, seen + 1);
        assert!(waited < Duration::from_secs(2), "{waited:?}");
        assert_eq!(shared.wait_change(version, Duration::from_millis(10)), version, "times out without a change");
    }
}
