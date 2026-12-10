//! Shared state and events between the components of the daemon.
//!
//! The [`Bus`] holds values that change rarely but are read every frame
//! (the configuration, the outputs) in [`Watch`]es: readers compare a
//! version number, which is a single atomic load, and only lock to clone
//! the new value when it changed. Discrete requests (open the launcher,
//! lock, quit) are [`Command`]s sent to the daemon's main loop.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};

use crate::core::config::Config;

/// A value with a version that is bumped on every change.
pub struct Watch<T> {
    version: AtomicU64,
    value: Mutex<Arc<T>>,
}

impl<T> Watch<T> {
    pub fn new(value: T) -> Self {
        Self { version: AtomicU64::new(1), value: Mutex::new(Arc::new(value)) }
    }

    /// The current version, without locking.
    pub fn version(&self) -> u64 {
        self.version.load(Ordering::Acquire)
    }

    pub fn get(&self) -> Arc<T> {
        self.value.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// The value and its version, consistent with each other.
    pub fn get_versioned(&self) -> (Arc<T>, u64) {
        let value = self.value.lock().unwrap_or_else(|e| e.into_inner());
        (value.clone(), self.version())
    }

    pub fn set(&self, value: T) {
        let mut slot = self.value.lock().unwrap_or_else(|e| e.into_inner());
        *slot = Arc::new(value);
        // bumped while holding the lock, so `get_versioned` stays consistent
        self.version.fetch_add(1, Ordering::AcqRel);
    }
}

/// What the daemon's main loop is asked to do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    /// Toggle, open (`Some(true)`) or close (`Some(false)`) the launcher.
    Launcher(Option<bool>),
    /// Lock the session.
    Lock,
    /// Lock because the session was idle: a keypress within the grace
    /// period unlocks.
    IdleLock,
    /// Stop every component and exit.
    Quit,
}

/// An output known to the daemon.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Output {
    /// Connector name, `None` when the compositor doesn't send names
    /// (`wl_output` older than version 4).
    pub name: Option<String>,
    pub description: Option<String>,
    pub width: i32,
    pub height: i32,
    pub scale: i32,
}

struct Inner {
    config: Watch<Config>,
    outputs: Watch<Vec<Output>>,
    /// Bumped when the wallpaper selection changes.
    wallpaper: AtomicU64,
    stopping: AtomicBool,
    commands: Mutex<Option<Sender<Command>>>,
}

/// Handle to the shared state, cheap to clone.
#[derive(Clone)]
pub struct Bus(Arc<Inner>);

impl Bus {
    /// A bus and the receiving end of its commands.
    pub fn new(config: Config) -> (Self, Receiver<Command>) {
        let (tx, rx) = mpsc::channel();
        let bus = Self(Arc::new(Inner {
            config: Watch::new(config),
            outputs: Watch::new(Vec::new()),
            wallpaper: AtomicU64::new(0),
            stopping: AtomicBool::new(false),
            commands: Mutex::new(Some(tx)),
        }));
        (bus, rx)
    }

    pub fn config(&self) -> &Watch<Config> {
        &self.0.config
    }

    pub fn outputs(&self) -> &Watch<Vec<Output>> {
        &self.0.outputs
    }

    /// Changes whenever the wallpaper selection changed.
    pub fn wallpaper_version(&self) -> u64 {
        self.0.wallpaper.load(Ordering::Acquire)
    }

    pub fn wallpaper_changed(&self) {
        self.0.wallpaper.fetch_add(1, Ordering::AcqRel);
    }

    /// Sends a command to the daemon. Returns `false` when nothing listens.
    pub fn send(&self, command: Command) -> bool {
        let sender = self.0.commands.lock().unwrap_or_else(|e| e.into_inner());
        sender.as_ref().is_some_and(|tx| tx.send(command).is_ok())
    }

    /// Asks every component to stop.
    pub fn stop(&self) {
        self.0.stopping.store(true, Ordering::Release);
    }

    pub fn stopping(&self) -> bool {
        self.0.stopping.load(Ordering::Acquire)
    }
}

/// What a component instance watches to know when to stop or restart:
/// the configuration version it was started with.
#[derive(Clone)]
pub struct Lifetime {
    pub bus: Bus,
    config_version: u64,
}

impl Lifetime {
    pub fn new(bus: &Bus, config_version: u64) -> Self {
        Self { bus: bus.clone(), config_version }
    }

    /// The component should return: the daemon stops, or the configuration
    /// changed and the component is restarted with the new one.
    pub fn over(&self) -> bool {
        self.bus.stopping() || self.bus.config().version() != self.config_version
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn watch_versions_follow_changes() {
        let watch = Watch::new(1);
        let v = watch.version();
        assert_eq!(*watch.get(), 1);
        watch.set(2);
        assert!(watch.version() > v);
        let (value, version) = watch.get_versioned();
        assert_eq!((*value, version), (2, watch.version()));
    }

    #[test]
    fn lifetime_ends_on_config_change_and_stop() {
        let (bus, rx) = Bus::new(Config::default());
        let life = Lifetime::new(&bus, bus.config().version());
        assert!(!life.over());
        bus.config().set(Config::default());
        assert!(life.over());
        let life = Lifetime::new(&bus, bus.config().version());
        bus.stop();
        assert!(life.over());
        assert!(bus.send(Command::Lock));
        assert_eq!(rx.try_recv(), Ok(Command::Lock));
    }
}
