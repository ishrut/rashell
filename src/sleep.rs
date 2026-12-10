//! Locking before the machine sleeps, and on `loginctl lock-session`
//! (`[lock] before_sleep`): logind waits for the lock through a delay
//! inhibitor.

use std::os::fd::OwnedFd;
use std::time::Duration;

use crate::core::bus::{Bus, Command};

const LOGIN: &str = "org.freedesktop.login1";

fn sleep_inhibitor(conn: &zbus::blocking::Connection) -> Option<OwnedFd> {
    let proxy = zbus::blocking::Proxy::new(conn, LOGIN, "/org/freedesktop/login1", "org.freedesktop.login1.Manager").ok()?;
    let fd: zbus::zvariant::OwnedFd = proxy.call("Inhibit", &("sleep", "rashell", "lock the screen first", "delay")).ok()?;
    Some(fd.into())
}

fn wanted(bus: &Bus) -> bool {
    bus.config().get().lock.before_sleep
}

/// Locks before the machine sleeps and when logind asks.
pub fn watch(bus: &Bus) {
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
            if wanted(&session_bus) {
                session_bus.send(Command::Lock);
            }
        }
    });
    let Ok(manager) = zbus::blocking::Proxy::new(&conn, LOGIN, "/org/freedesktop/login1", "org.freedesktop.login1.Manager") else { return };
    let Ok(signals) = manager.receive_signal("PrepareForSleep") else { return };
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
