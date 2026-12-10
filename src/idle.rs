//! Idle and power management, opt-in with `[idle] enabled = true` so it
//! never fights swayidle, hypridle or another shell:
//!
//! - idle stages over `ext-idle-notify-v1`: dim, lock, screens off,
//!   suspend, with their own timeouts on battery. Applications' idle
//!   inhibitors (and caffeine) hold them off, and so do media playing and
//!   fullscreen windows when asked;
//! - locking before sleep (a logind delay inhibitor) and on
//!   `loginctl lock-session`.
//!
//! Battery alerts run whether or not idle management is on: notifications
//! at `[battery] warn` and `critical`, and an action at `action_at`.

use std::collections::HashMap;
use std::os::fd::{AsRawFd, OwnedFd};
use std::time::{Duration, Instant};

use wayland_client::protocol::{wl_registry, wl_seat};
use wayland_client::{Connection, Dispatch, QueueHandle};
use wayland_protocols::ext::idle_notify::v1::client::{
    ext_idle_notification_v1::{self, ExtIdleNotificationV1},
    ext_idle_notifier_v1::ExtIdleNotifierV1,
};

use crate::core::bus::{Bus, Command};
use crate::core::config::Config;
use crate::services::Shared;

/// The stages, in order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Stage {
    Dim,
    Lock,
    ScreenOff,
    Suspend,
}

/// The timeouts in use (seconds, 0 for never): the battery's while on battery.
pub fn timeouts(config: &Config, on_battery: bool) -> [(Stage, u32); 4] {
    let ac = &config.idle;
    let battery = &config.idle.battery;
    let pick = |ac: u32, battery: Option<u32>| if on_battery { battery.unwrap_or(ac) } else { ac };
    [
        (Stage::Dim, pick(ac.dim, battery.dim)),
        (Stage::Lock, pick(ac.lock, battery.lock)),
        (Stage::ScreenOff, pick(ac.screen_off, battery.screen_off)),
        (Stage::Suspend, pick(ac.suspend, battery.suspend)),
    ]
}

/// Whether idling should wait: media plays, or a window is fullscreen.
fn inhibited(config: &Config, shared: &Shared, output_sizes: &[(String, (u32, u32))]) -> bool {
    let status = shared.lock();
    if config.idle.inhibit_media && status.player.list.iter().any(|p| p.status == "Playing") {
        return true;
    }
    config.idle.inhibit_fullscreen && fullscreen(&status.compositor, output_sizes)
}

/// Whether a window is fullscreen: as large as its output, on a workspace
/// shown there.
pub fn fullscreen(compositor: &crate::compositor::State, output_sizes: &[(String, (u32, u32))]) -> bool {
    compositor.windows.iter().any(|w| {
        let Some(ws) = w.workspace_id.and_then(|id| compositor.workspaces.iter().find(|ws| ws.id == id && ws.is_active)) else { return false };
        let Some((_, size)) = output_sizes.iter().find(|(name, _)| Some(name) == ws.output.as_ref()) else { return false };
        w.size.is_some_and(|(width, height)| width >= size.0 && height >= size.1)
    })
}

#[derive(Default)]
struct State {
    seat: Option<wl_seat::WlSeat>,
    notifier: Option<ExtIdleNotifierV1>,
    /// Stages that went idle and haven't resumed.
    idle: Vec<Stage>,
    /// Stages that just went idle, to act on.
    fired: Vec<Stage>,
    resumed: Vec<Stage>,
}

impl Dispatch<wl_registry::WlRegistry, ()> for State {
    fn event(state: &mut Self, registry: &wl_registry::WlRegistry, event: wl_registry::Event, _: &(), _: &Connection, qh: &QueueHandle<Self>) {
        if let wl_registry::Event::Global { name, interface, version } = event {
            match interface.as_str() {
                "wl_seat" if state.seat.is_none() => state.seat = Some(registry.bind(name, version.min(7), qh, ())),
                "ext_idle_notifier_v1" => state.notifier = Some(registry.bind(name, 1, qh, ())),
                _ => {}
            }
        }
    }
}

impl Dispatch<ExtIdleNotificationV1, Stage> for State {
    fn event(state: &mut Self, _: &ExtIdleNotificationV1, event: ext_idle_notification_v1::Event, stage: &Stage, _: &Connection, _: &QueueHandle<Self>) {
        match event {
            ext_idle_notification_v1::Event::Idled => {
                if !state.idle.contains(stage) {
                    state.idle.push(*stage);
                    state.fired.push(*stage);
                }
            }
            ext_idle_notification_v1::Event::Resumed => {
                state.idle.retain(|s| s != stage);
                state.resumed.push(*stage);
            }
            _ => {}
        }
    }
}

wayland_client::delegate_noop!(State: ignore wl_seat::WlSeat);
wayland_client::delegate_noop!(State: ignore ExtIdleNotifierV1);

fn act(stage: Stage, bus: &Bus, config: &Config) {
    crate::core::log::info!("idle: {stage:?}");
    let result = match stage {
        Stage::Dim => {
            crate::dim::set(crate::dim::Source::Idle, config.idle.dim_level);
            Ok(())
        }
        Stage::Lock => {
            bus.send(Command::IdleLock);
            Ok(())
        }
        Stage::ScreenOff => crate::compositor::get().power_off_monitors(),
        Stage::Suspend => {
            crate::ui::spawn_detached("systemctl", &["suspend"]);
            Ok(())
        }
    };
    if let Err(e) = result {
        crate::core::log::warn!("idle {stage:?}: {e}");
    }
}

fn resume(stage: Stage) {
    if stage == Stage::Dim {
        crate::dim::set(crate::dim::Source::Idle, 0.0);
    }
}

/// Runs the idle manager while `[idle] enabled` is on.
pub fn run(bus: &Bus, shared: Shared) {
    while !bus.stopping() {
        if bus.config().get().idle.enabled {
            if let Err(e) = manage(bus, &shared) {
                crate::core::log::warn!("idle management stopped: {e}");
                std::thread::sleep(Duration::from_secs(10));
            }
        } else {
            std::thread::sleep(Duration::from_secs(2));
        }
    }
}

fn manage(bus: &Bus, shared: &Shared) -> Result<(), String> {
    let conn = Connection::connect_to_env().map_err(|e| e.to_string())?;
    let mut queue = conn.new_event_queue();
    let qh = queue.handle();
    conn.display().get_registry(&qh, ());
    let mut state = State::default();
    queue.roundtrip(&mut state).map_err(|e| e.to_string())?;
    let (Some(seat), Some(notifier)) = (state.seat.clone(), state.notifier.clone()) else {
        return Err("the compositor has no ext-idle-notify protocol".into());
    };
    // the notifications, and what they were made for: timeouts and inhibition
    let mut notifications: Vec<ExtIdleNotificationV1> = Vec::new();
    let mut made_for: Option<([(Stage, u32); 4], bool)> = None;
    let mut sizes: Vec<(String, (u32, u32))> = Vec::new();
    let mut sizes_at = Instant::now() - Duration::from_secs(60);
    loop {
        let config = bus.config().get();
        if bus.stopping() || !config.idle.enabled {
            crate::dim::set(crate::dim::Source::Idle, 0.0);
            return Ok(());
        }
        if config.idle.inhibit_fullscreen && sizes_at.elapsed() > Duration::from_secs(10) {
            sizes = crate::compositor::get().output_sizes();
            sizes_at = Instant::now();
        }
        let on_battery = shared.lock().power.on_battery;
        let wanted = (timeouts(&config, on_battery), inhibited(&config, shared, &sizes));
        if made_for != Some(wanted) {
            for n in notifications.drain(..) {
                n.destroy();
            }
            // an inhibition undoes the dim, the rest stays as it is
            if state.idle.contains(&Stage::Dim) {
                resume(Stage::Dim);
            }
            state.idle.clear();
            if !wanted.1 {
                for (stage, secs) in wanted.0 {
                    if secs > 0 {
                        notifications.push(notifier.get_idle_notification(secs.saturating_mul(1000), &seat, &qh, stage));
                    }
                }
            }
            made_for = Some(wanted);
        }
        conn.flush().map_err(|e| e.to_string())?;
        if let Some(guard) = queue.prepare_read() {
            let mut poll = libc::pollfd { fd: guard.connection_fd().as_raw_fd(), events: libc::POLLIN, revents: 0 };
            // SAFETY: one valid pollfd
            if unsafe { libc::poll(&mut poll, 1, 1000) } > 0 {
                guard.read().map_err(|e| e.to_string())?;
            }
        }
        queue.dispatch_pending(&mut state).map_err(|e| e.to_string())?;
        for stage in std::mem::take(&mut state.fired) {
            act(stage, bus, &config);
        }
        for stage in std::mem::take(&mut state.resumed) {
            resume(stage);
        }
    }
}

// ---- logind: lock before sleep, and on lock-session ----

const LOGIN: &str = "org.freedesktop.login1";

fn sleep_inhibitor(conn: &zbus::blocking::Connection) -> Option<OwnedFd> {
    let proxy = zbus::blocking::Proxy::new(conn, LOGIN, "/org/freedesktop/login1", "org.freedesktop.login1.Manager").ok()?;
    let fd: zbus::zvariant::OwnedFd = proxy.call("Inhibit", &("sleep", "rashell", "lock the screen first", "delay")).ok()?;
    Some(fd.into())
}

/// Locks before the machine sleeps and when logind asks (`loginctl
/// lock-session`), while idle management and `lock_before_sleep` are on.
pub fn watch_sleep(bus: &Bus) {
    let Ok(conn) = zbus::blocking::Connection::system() else { return };
    // the lock-session signal of our session
    let session_conn = conn.clone();
    let session_bus = bus.clone();
    crate::services::spawn("lock-session", move || {
        let Ok(manager) = zbus::blocking::Proxy::new(&session_conn, LOGIN, "/org/freedesktop/login1", "org.freedesktop.login1.Manager") else { return };
        let path: Option<zbus::zvariant::OwnedObjectPath> = match std::env::var("XDG_SESSION_ID") {
            Ok(id) => manager.call("GetSession", &(id,)).ok(),
            Err(_) => manager.call("GetSessionByPID", &(std::process::id(),)).ok(),
        };
        let Some(path) = path else { return };
        let Ok(session) = zbus::blocking::Proxy::new(&session_conn, LOGIN, path, "org.freedesktop.login1.Session") else { return };
        let Ok(signals) = session.receive_signal("Lock") else { return };
        for _ in signals {
            let config = session_bus.config().get();
            if config.idle.enabled && config.idle.lock_before_sleep {
                session_bus.send(Command::Lock);
            }
        }
    });
    let Ok(manager) = zbus::blocking::Proxy::new(&conn, LOGIN, "/org/freedesktop/login1", "org.freedesktop.login1.Manager") else { return };
    let Ok(signals) = manager.receive_signal("PrepareForSleep") else { return };
    let wanted = |bus: &Bus| {
        let config = bus.config().get();
        config.idle.enabled && config.idle.lock_before_sleep
    };
    let mut inhibitor = if wanted(bus) { sleep_inhibitor(&conn) } else { None };
    for signal in signals {
        let going: bool = signal.body().deserialize().unwrap_or(false);
        if going && wanted(bus) {
            bus.send(Command::Lock);
            // the lock surfaces need a moment before the screens go
            std::thread::sleep(Duration::from_millis(1500));
            drop(inhibitor.take());
        } else if !going {
            inhibitor = if wanted(bus) { sleep_inhibitor(&conn) } else { None };
        }
    }
}

// ---- battery alerts ----

/// What to say or do at a battery level, once per discharge.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Alert {
    Warn,
    Critical,
    Action,
}

/// The alert due at `percent` while discharging, the most urgent first.
fn alert(config: &Config, percent: f32) -> Option<Alert> {
    let b = &config.battery;
    if b.action != "none" && percent <= b.action_at as f32 {
        Some(Alert::Action)
    } else if percent <= b.critical as f32 {
        Some(Alert::Critical)
    } else if percent <= b.warn as f32 {
        Some(Alert::Warn)
    } else {
        None
    }
}

/// Watches the system battery for alerts.
pub fn watch_battery(bus: &Bus, shared: Shared) {
    let mut done: HashMap<Alert, bool> = HashMap::new();
    while !bus.stopping() {
        std::thread::sleep(Duration::from_secs(10));
        let config = bus.config().get();
        if !config.battery.alerts {
            continue;
        }
        let battery = shared.lock().power.batteries.iter().find(|b| b.system).cloned();
        let Some(battery) = battery else { continue };
        if battery.state != "discharging" {
            done.clear();
            continue;
        }
        let Some(alert) = alert(&config, battery.percent) else { continue };
        if done.insert(alert, true).is_some() {
            continue;
        }
        let percent = battery.percent.round();
        match alert {
            Alert::Warn => crate::services::notifications::notify("Battery low", &format!("{percent}% left"), 1),
            Alert::Critical => crate::services::notifications::notify("Battery critical", &format!("{percent}% left, plug the charger in"), 2),
            Alert::Action => {
                crate::services::notifications::notify("Battery empty", &format!("{percent}% left: {} now", config.battery.action), 2);
                let verb = match config.battery.action.as_str() {
                    "hibernate" => "hibernate",
                    "poweroff" => "poweroff",
                    _ => "suspend",
                };
                std::thread::sleep(Duration::from_secs(5));
                crate::ui::spawn_detached("systemctl", &[verb]);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn timeouts_follow_the_power_source() {
        let mut config = Config::default();
        config.idle.battery.lock = Some(60);
        let ac = timeouts(&config, false);
        let battery = timeouts(&config, true);
        assert_eq!(ac[1], (Stage::Lock, config.idle.lock));
        assert_eq!(battery[1], (Stage::Lock, 60));
        assert_eq!((ac[0], battery[0]), ((Stage::Dim, 240), (Stage::Dim, 120)));
        config.idle.battery.dim = None;
        assert_eq!(timeouts(&config, true)[0], ac[0]);
    }

    #[test]
    fn battery_alerts() {
        let mut config = Config::default();
        assert_eq!(alert(&config, 50.0), None);
        assert_eq!(alert(&config, 14.0), Some(Alert::Warn));
        assert_eq!(alert(&config, 4.0), Some(Alert::Critical));
        assert_eq!(alert(&config, 2.0), Some(Alert::Critical));
        config.battery.action = "hibernate".into();
        assert_eq!(alert(&config, 2.0), Some(Alert::Action));
    }

    #[test]
    fn fullscreen_and_media_inhibit() {
        let shared = Shared::default();
        let config = Config::default();
        {
            let mut status = shared.lock();
            status.compositor.workspaces.push(crate::compositor::Workspace { id: 1, idx: 1, name: None, output: Some("DP-1".into()), is_active: true, is_focused: true, is_urgent: false });
            status.compositor.windows.push(crate::compositor::Window { id: 1, title: None, app_id: None, workspace_id: Some(1), is_focused: true, is_urgent: false, order: (0, 0), size: Some((1920, 1080)) });
        }
        let sizes = vec![("DP-1".to_string(), (1920, 1080))];
        assert!(inhibited(&config, &shared, &sizes));
        assert!(!inhibited(&config, &shared, &[("DP-1".to_string(), (2560, 1440))]));
    }
}
