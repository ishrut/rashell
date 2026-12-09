//! Background services collecting the state shown by the bar and its popups.
//!
//! Each service runs in its own thread and writes into the shared [`Status`].
//! Actions (changing the volume, connecting a device, ...) run on short lived
//! threads and then [`Kick`] their service so the change shows up immediately.

pub mod audio;
pub mod bluetooth;
pub mod clipboard;
pub mod mpris;
pub mod network;
pub mod notifications;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use crate::compositor;

#[derive(Default)]
pub struct Status {
    pub compositor: compositor::State,
    pub audio: audio::Audio,
    pub network: network::Network,
    pub bluetooth: bluetooth::Bluetooth,
    pub player: mpris::Players,
    pub clipboard: Vec<String>,
    pub notifications: notifications::Center,
    /// Popups set this to poll the services that are expensive to query
    /// (wifi scans, bluetooth discovery results) more often.
    pub popup_open: bool,
}

#[derive(Clone, Default)]
pub struct Shared(Arc<Mutex<Status>>);

impl Shared {
    pub fn lock(&self) -> MutexGuard<'_, Status> {
        // a panicking service thread must not take the bar down with it
        self.0.lock().unwrap_or_else(|e| e.into_inner())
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
    pub audio: Kick,
    pub network: Kick,
    pub bluetooth: Kick,
    pub player: Kick,
    pub notifications: Kick,
    pub clipboard: clipboard::Clipboard,
}

impl Services {
    pub fn start(history_size: usize) -> Self {
        let shared = Shared::default();
        let services = Self {
            audio: Kick::default(),
            network: Kick::default(),
            bluetooth: Kick::default(),
            player: Kick::default(),
            notifications: Kick::default(),
            clipboard: clipboard::Clipboard::start(shared.clone(), history_size.min(50)),
            shared,
        };

        let shared = services.shared.clone();
        spawn("compositor", move || compositor::get().follow(&mut |state| shared.lock().compositor = state.clone()));
        let (shared, kick) = (services.shared.clone(), services.audio.clone());
        spawn("audio", move || audio::run(shared, kick));
        let (shared, kick) = (services.shared.clone(), services.network.clone());
        spawn("network", move || network::run(shared, kick));
        let (shared, kick) = (services.shared.clone(), services.bluetooth.clone());
        spawn("bluetooth", move || bluetooth::run(shared, kick));
        let (shared, kick) = (services.shared.clone(), services.player.clone());
        spawn("mpris", move || mpris::run(shared, kick));
        let (shared, kick) = (services.shared.clone(), services.notifications.clone());
        spawn("notifications", move || notifications::run(shared, kick));
        services
    }

    /// Runs `action` on a background thread, then kicks `kick`.
    pub fn act(&self, kick: &Kick, action: impl FnOnce() + Send + 'static) {
        let kick = kick.clone();
        std::thread::spawn(move || {
            action();
            kick.kick();
        });
    }
}

pub fn spawn(name: &str, f: impl FnOnce() + Send + 'static) {
    std::thread::Builder::new()
        .name(name.into())
        .spawn(f)
        .expect("failed to spawn a thread");
}
